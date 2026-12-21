# Sample-exact viewport micro-triangle LOD

Partial work for #167; not a replacement for #1175 (source mesh sampling and staging), #975 (picking index), or #842/#866 (raster optimizations). Base: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`.

## Contract

For dense scenes (>100,000 retained triangles), the depth raster checks triangles with projected extent <=1 actual texture pixel on both axes. Perspective eye distance and orthographic zoom determine screen extent; actual rounded texture dimensions incorporate DPI and the existing raster-pixel cap. The allowed visual/pick error budget for this first implementation is zero **relative to the full retained scene rendered at the same raster resolution**. Test the exact raster sample predicate before lighting; triangles that cover any sample take the original shading path. Preserve original order, depth ties, and per-pixel node IDs. Large or uncertain triangles take the original path. Do not apply the raster rule to the painter/wireframe or rectangle selection, which retain all scene triangles. No tessellation, exact geometry, export, model, or dependency changes.

The existing 200,000-triangle scene-build cap is unchanged, so this does NOT certify exact selection of faces omitted at scene construction. #1175 changes that sampling independently. This is sample-level LOD, not geometric decimation or a new GPU renderer. It removes the previous arbitrary every-fourth subpixel face thinning; compared with that lossy baseline CPU time may increase. Full-detail painter work and rectangle selection memory can also increase. Do not claim a speedup without measurements.

## Reproduction

- `cargo fmt --all -- --check`
- `cargo check --all-targets --locked`
- `cargo clippy --all-targets --locked -- -D warnings`
- `cargo test --all-targets --locked`
- `cargo test --release --locked --bin NODES benchmark_sample_exact_lod -- --ignored --nocapture --test-threads=1` (if the executable target name differs, use `cargo test --release --locked --all-targets benchmark_sample_exact_lod -- --ignored --nocapture --test-threads=1`).

Unit tests compare full and LOD RGBA buffers exactly and compare the resolved node ID of every owner pixel, under perspective/orthographic projection, zoom, fractional DPI and different eye distances. They also cover winding, boundary samples, invalid positions, and retention of rectangle-selection triangles. The ignored benchmark reports alternating CPU projection times, raster submissions and logical RGBA texture payload for 100,001/200,000 retained triangles; this is not presentation FPS or physical VRAM. Capture median and p95 by configuration. Compare additionally against the old lossy main using identical scene and camera trajectories, including painter and selection costs.

## Hardware verification (pending)

Use the same release build profile, adapter/driver and viewport resolution on base/head, record full SHAs. Load 100k/1M source-face models (report retained scene triangle count and cap), rotate/zoom near/far for 30s per condition, repeat 5 times after warm-up. Record presentation FPS, p50/p95 frame interval and CPU projection time separately. Record physical GPU process-memory usage from OS/driver tools and logical texture size separately; the default eframe/glow path uploads a CPU RGBA texture, so triangle staging bytes are not VRAM. Capture paired full-detail and LOD images and report changed pixels, maximum channel difference and owner mismatches; compare to old main separately. Verify foreground tiny faces, occlusion ties, wireframe/box selection, and unchanged export bytes for the same model. Do not claim GPU or native timings from CI alone.

No local Rust/Cargo, direct clone, or physical GPU was available when authoring. Exact-head CI and real hardware data are outstanding; keep draft until verified.
