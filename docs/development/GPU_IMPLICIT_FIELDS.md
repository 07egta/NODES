# GPU implicit field grids (opt-in experiment)

Refs #165, #169 (partial grid sampling only), #408 (registry intentionally untouched).

## Boundary

This extends `tools/gpu-compute`, the existing opt-in DX12/Vulkan batch
engine. It is **not yet wired into desktop graph evaluation or mesh extraction**.
No root dependency, scheduler, renderer, node registry, ShrinkWrap, or isosurface
algorithm changes. The desktop vector-only API in `src/compute_wgpu.rs` is
separate; #885 can proceed independently. #1081 owns ShrinkWrap.

`fields::sample_grid` streams scalar tiles to a caller. Grid dimensions are
sample counts, not cell counts; global X-fastest indexing is independent of
tile capacity. Negative values are inside, zero is the isosurface. Primitive
distances use model units. TPMS and metaball values are dimensionless level
functions; the graded TPMS envelope follows the existing mixed-unit clipping
convention in `src/implicit_fields.rs` and is not a metric SDF. BCC and
simple-cubic struts are periodic and unclipped. General expression evaluation,
Voronoi/nearest-seed distance transform, mesh quality certification and
desktop integration remain follow-ups.

## Kernel and safety

- Sphere, box, torus, cylinder, plane, six sharp/smooth two-primitive
  combinations, normalized gyroid/Schwarz P/diamond/Neovius/I-WP, graded
  box/cylinder TPMS, graded cubic/BCC struts and two metaballs.
- GPU reconstructs each point from its global integer grid index, origin,
  spacing and dimensions; only two vec4 metadata records and one 64-byte
  uniform are uploaded for each tile. Existing persistent buffers and
  submission/readback/device retirement are reused.
- CPU f64 reference uses original (not f32-rounded) grid and field parameters,
  matching the existing CPU formulas independently. BCC uses the nearest
  diagonal in the absolute-value octant; the CPU test compares against all
  eight segments.
- At most 1,024 samples per axis and 67,108,864 overall; tile size at most
  existing MAX_COUNT and the engine's capacity. Engine budget checks bound
  retained logical GPU buffers (64 bytes per capacity entry + 64); actual
  driver memory and queue staging are not included. Output is streamed, not
  automatically allocated as a full volume. The example intentionally collects
  outputs for a full offline audit.
- A successful tile upload is 96 bytes instead of 32*N + 64 bytes in the
  old point-array route; readback remains 16*N bytes. At N=65,536 the
  theoretical input transfer is 2,097,216 -> 96 bytes (not a measured speedup).
- Invalid/non-finite input, unrepresentable f32 parameters, collapsed grid
  coordinates and periodic arguments outside the conservative local domain
  are rejected or routed to f64 as appropriate. Values outside the GPU numeric
  domain are never silently clamped. A dispatch/validation failure recomputes
  the entire current tile on CPU and disables GPU for the rest of that call.
  Initialization failure must be handled by the caller; the example reports
  the reason and uses CPU. Cancellation or callback errors return an error;
  callers must discard any previously emitted tiles on failure.
- Default `Validation::Full` checks every sample against an absolute +
  relative tolerance and preserves negative/ non-negative classification.
  This is verification, not necessarily acceleration. `Validation::Preview`
  is explicitly opt-in: check endpoints, each 256th global index and
  near-zero candidate values. Unsampled values have no certified error bound.
  Use the CPU or fully verified route for authoritative data; neither
  sampled fields nor their meshes alone guarantee manufacturability.
  Report fields distinguish verified, preview and CPU/fallback tiles, checked
  sample count, maximum checked error, dispatch/validation wall time and
  logical buffer bytes.

## Reproduction

From the repository root (Rust >=1.88, platform GPU dependencies as needed):

```sh
cargo test --manifest-path tools/gpu-compute/Cargo.toml
cargo test --manifest-path tools/gpu-compute/Cargo.toml physical_gpu_fields_and_tile_boundary -- --ignored --nocapture
cargo run --release --manifest-path tools/gpu-compute/Cargo.toml --example field_grid -- --cpu
cargo run --release --manifest-path tools/gpu-compute/Cargo.toml --example field_grid -- --dx12
cargo run --release --manifest-path tools/gpu-compute/Cargo.toml --example field_grid -- --vulkan 256 8
cargo run --release --manifest-path tools/gpu-compute/Cargo.toml --example field_grid -- --vulkan 32 0
```

The last command deliberately requests zero GPU budget and reports CPU-only
fallback, exiting nonzero because hardware acceptance was not met. Default
benchmark resolutions: 32^3, 64^3, 128^3; optional 256^3 run needs additional
host memory for two f64 result arrays. One warm-up and three recorded repeats.
The benchmark logs adapter, initialization, transfer-inclusive GPU dispatch,
validation, total CPU/GPU times, all-point error audit outside the timer,
sign changes, fallback reasons and bytes. A fallback or out-of-tolerance
audit is not presented as hardware acceleration success.

No Rust toolchain or physical GPU is available in the authoring environment.
The Rust/Naga tests and actual device measurements have **not been run**.
Do not merge until compilation, CPU tests and physical Intel Arc/DX12 or
Vulkan testing have been completed; publish observed measurements rather than
assuming a speedup from theoretical transfer savings.

## Bounded grid and extraction preflight

`Grid::from_bounds` selects per-axis counts from an explicit maximum pitch, preserving anisotropic bounds without silently reducing resolution. It rejects unrepresentable grids and limit violations. `sample_grid_bounded` reduces the streaming tile size (not the resolution) to a logical host budget of 96 + 24 bytes per sample, excluding caller/driver storage. `sample_closed_grid` requires full validation, positive outer samples, and at least one negative interior sample; discard all output on failure. This is a necessary sampled boundary test, not a watertightness or manifold certificate. Actual extraction via the existing CPU mesher and mesh audit remain integration work. Periodic CPU phase reduction precedes scaling for tiny cells; full validation distinguishes exact zero from positive values as well as negative classification. The new tests include anisotropic bounds, budget and empty/clipped field rejection, exact-zero classification and tiny periodic cells.

The root test `tests/implicit_field_quality.rs` exercises the existing CPU marching-tetrahedra implementation and indexed mesh audit at three sphere and two clipped gyroid resolutions. Sphere checks analytic radius/volume, gyroid checks a conservative level residual bound (not a metric distance). These tests do not prove the standalone GPU sampler is connected to production extraction. The Windows standalone job for `eb2db0df` passed cargo check and all-target tests; fmt and strict Clippy failed, including inherited shared-library issues. Formatting in the field-owned paths is applied from that job's verified rustfmt diff. Shared scheduler/dispatch formatting and lint remediation are left for the owner to avoid parallel conflicts.
