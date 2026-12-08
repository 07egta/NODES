# Resident compute to instancing experiment (#1358, #1359)

This stacked change extends PR #1195's existing offscreen OpenGL fixture, not the desktop renderer. Baseline parent: `45dcdc6b4819eeb70d911f7b02cbc21f3ace1f96`; main inspected at `29305e2b9b9015ac1143966cab004438eed03623`. The parent is unmerged. Merge/review into #1195's branch first; do not merge into main. #1099 owns generic residency/epoch policy, #885 owns reusable wgpu vector buffers, #1193 owns dirty uploads (stacked on #885), #1175 owns mesh streaming and viewport sampling. No files in those PRs are modified. #1195's original benchmark is unchanged.

## Contract and limits

- Each context owns one shared preview mesh and two compute stages. Resident mode binds the first stage's output as the second stage's input and the second stage's output as the instanced vertex buffer. The control uses the same two shaders, the same single instanced draw, and the same visual workload, but reads back and uploads at both boundaries. All uses are synchronized by `glFinish`; memory barriers cover storage, vertex fetch and buffer read. No cross-context sharing is implied.
- A fixed-size mesh and fixed-size instance batch carry independently monotone revisions; validate both before upload, reject conflicting or stale revisions, use exact byte comparisons and a contiguous dirty range aligned to whole records. Unchanged input is not uploaded even at a newer revision. Partial GL failure retires the batch. Context destruction makes old leases unusable, and a new context must upload from canonical CPU data. Capacity is capped at 100,000 instances and 32 MiB logical buffer payload per batch. The two modes coexist during measurement; textures, driver overhead, staging and RAM are not included in this cap. This is a synchronous prototype, not an asynchronous submission/fence allocator. A real driver reset, context lost during dispatch, and automatic production fallback are not tested; `cpu_reference` supplies a GPU-free, bit-exact oracle for the two preview transformations only.
- No f64 CAD, topology, object IDs, save/export contracts, viewport or wgpu backend changed. The CPU rasterizer and Glow currently cannot directly share this GPU data with wgpu. Native renderer integration must agree with #1099/#885/#1193/#1175, including epoch keys, adapter feature detection, device-loss callback, pinning, checked f32 preview conversion, visibility and selection parity, and fallback to the canonical CPU CAD geometry. Do not claim these issues complete.

## Run

From the root of this stacked checkout:

```
python tools/gpu-instancing-lab/resident_chain.py --self-test
python tools/gpu-instancing-lab/resident_chain.py --counts 1000 10000 100000 --samples 20
```

Self-test needs only Python 3; the experiment needs Linux libEGL/libGL and a current OpenGL 4.3+ compute context via the parent helper. `LIBGL_ALWAYS_SOFTWARE=1` can select Mesa software rendering. A real Intel Arc run is a separate acceptance gate; record driver/device and OS, base and candidate SHA, actual GPU and CPU timings and RAM/VRAM from hardware telemetry, warmup and paired samples including readback. The software-run raw receipt is `resident-chain-llvmpipe.jsonl` (Mesa 25.0.7, LLVM 19.1.7, 1024x1024). Times are synchronized wall clock, not GPU timestamps or desktop FPS. Readback of verification images and packed output is outside timed frames and recorded separately. Logical buffer sizes are actual requested GL buffer allocations, not actual VRAM. Measured no-copy bridge traffic is an API payload count, not PCIe traffic. No blanket speedup is claimed.

## Regression coverage

All 111,000 center colors and two-word IDs, full framebuffer equality before/after independent instance color and geometry changes, packed compute output bit equality versus CPU oracle, unchanged and dirty update byte counts, conflicting/stale revisions with validation before mutation, non-multiple-of-64 dispatch, uninitialized/retired leases, real context destruction and recreation. CPU and GPU source blob should be verified against the exact tested files. The existing parent fixture covers overlapping depth in both orders. Real driver loss, async lifetime, physical VRAM, Windows rendering, full CAD geometry/save parity, and native paired release benchmarks remain open.
