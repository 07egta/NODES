# Independent background-grid display audit and legacy baseline

Pinned main: [54b8034b38e25038460ccc14e0ae30952ddf6565](https://github.com/07egta/NODES/commit/54b8034b38e25038460ccc14e0ae30952ddf6565).
The earlier parallel Draft [#1630](https://github.com/07egta/NODES/pull/1630) owns the actual adaptive background renderer and its candidate fixtures. This change intentionally contains **no application code or competing implementation**. It freezes the former renderer in a separate integration-test target (rather than touching the canvas test files owned by #1630), for before/after comparison. It does not require the candidate to have a particular LOD algorithm, line style or batching API.

## Observed baseline

In `src/canvas.rs` at the pinned SHA the grid uses `GRID = 24`, `spacing = GRID * zoom`, and draws one radius-0.8 logical-point filled circle per intersection when spacing is at least 8. The first mark on each axis is the canvas edge plus `pan.rem_euclid(spacing)`. Zoom range is 0.1–2.5. The grid disappears below the threshold; there are no thin continuous lines in this implementation.

For zero canvas origin, integer-exact spacing, positive viewport extent L and phase p in [0,s), the number on one axis is max(0, ceil((L-p)/s)); multiply the axis counts. The following exact counts exclude the background rectangle and other canvas elements.

| Logical viewport | Zoom | Pan | Baseline dot shapes |
| --- | ---: | --- | ---: |
| 1280 × 800 | 0.10 | (0, 0) | 0 |
| 1280 × 800 | 0.33 | (0, 0) | 0 |
| 1280 × 800 | 1/3 | (0, 0) | 16,000 |
| 1280 × 800 | 0.50 | (0, 0) | 7,169 |
| 1280 × 800 | 1.00 | (0, 0) | 1,836 |
| 1280 × 800 | 2.50 | (0, 0) | 308 |
| 1920 × 1080 | 1/3 | (0, 0) | 32,400 |
| 3840 × 2160 | 1/3 | (-4, 6) | 129,600 |
| 3840 × 2160 | 1.00 | (0, 0) | 14,400 |
| 1920 × 1080 | 1.00 | (-12, 17) | 3,600 |
| 1920 × 1080 | 1.00 | hidden | 0 |

Independent calculation performed in JavaScript with Math.fround to reproduce f32 stepping: 10,000 seeded cases (0x16322026), viewport up to 7680 × 4320, integer-exact spacings 8/12/24/48/60, signed integer pans ±10000, compared to the above integer count formula. Zero mismatches; maximum sampled legacy dot count 504,137. This is an arithmetic model, not a Rust/egui execution or GPU measurement.

## Contrast and subpixel reference

These ratios use WCAG relative luminance of the opaque RGB theme tokens, not the actual antialiased dot or a mandatory text/accessibility threshold. The dot is decorative. Values rounded to two decimals.

| Mode | Background RGB | Dot RGB | Opaque contrast |
| --- | --- | --- | ---: |
| Melt | 24,24,25 | 48,48,50 | 1.35 |
| Dark | 22,26,28 | 52,60,62 | 1.55 |
| Light | 240,243,245 | 205,214,207 | 1.33 |
| OLED | 0,0,0 | 38,38,42 | 1.39 |
| High contrast | 0,0,0 | 78,78,78 | 2.52 |

Independent ideal-disk area sampling: radius 0.8 * DPR physical pixels, 8 × 8 fractional center phases, 32 × 32 samples per pixel over a 7 × 7 pixel neighborhood. Peak individual pixel coverage ranged from 0.502–1.000 at DPR 1, 0.788–1.000 at 1.25, 0.952–1.000 at 1.5, and 1.000 at 2 and 3. Total covered area stayed constant at each sampled DPR. This illustrates a potential subpixel contrast variation, **not** measured egui rasterization/flicker. Aligning marks to physical pixels can stabilize coverage, but may introduce small positional steps; do not alter the world/grid coordinate contract.

## Native headless reference

Run from this branch with the locked Rust toolchain and the same release profile/machine as the candidate:

```sh
cargo test --locked --test canvas_background_grid_baseline
cargo test --release --locked --test canvas_background_grid_baseline benchmark_legacy_background_grid -- --exact --ignored --nocapture --test-threads=1
```

The fixture checks recorded circle counts, hidden behavior, negative pan and nonzero viewport origin at DPR 1/1.25/1.5/2. The ignored benchmark runs 30 frames per scenario (first five warm-up), with fractional pan, reporting p50/p95 CPU draw+tessellate time and mean circle count. It times paint and tessellation separately and sums them, excluding dot-count inspection from the reported elapsed time. Use the same convention in the candidate measurement. It excludes input handling, nodes, other overlays, GPU submission, presentation and actual display flicker. No wall-clock threshold is asserted in CI. Native execution and screenshots are not available in the current session; no native timing or CI success is claimed. The source is a frozen old implementation, not a test of #1630.

## Candidate acceptance matrix (review separately at its exact HEAD)

| Check | Procedure and expected observation |
| --- | --- |
| Density cutoff | Sweep 0.10 → 2.50 → 0.10; densely sample 0.30–0.36 and all new LOD boundaries. The former 0.33/1/3 jump must not recur as a whole-grid disappearance. Coarse world-aligned marks remain visible; density stays bounded. |
| Phase | At logical rect min (17,31), pan (-7,3), zoom 1: former 24-unit lattice starts at (34,34), then (34,58), (58,34), (58,58) in a 49 × 49 viewport. Candidate may thin this lattice; its retained marks should correspond to integer multiples of GRID before display-only pixel rounding. |
| Contrast | Switch all five theme modes at fixed zoom and pan. Coarse dots should remain distinguishable from their own background; fine marks should fade without reversing contrast, and high-contrast mode should not regress. |
| Subpixel motion | At DPR 1/1.25/1.5/2, move pan in 1/8 physical-pixel steps, record successive actual frames; compare dot coverage and brightness at fixed LOD and crossing boundaries. No false claim from idealized disk or shape fixtures alone. |
| Resize/clipping | Nonzero canvas origin, narrow or empty canvas, 1280 × 800 / 1920 × 1080 / 3840 × 2160 logical sizes; pan both signs and near supported bounds. No marks painted outside the clip; no unbounded iteration or allocation. |
| Work | Compare same viewport, zoom, theme, DPR and pan sequence to reference. Report submitted shape/mesh counts (and vertices/indices if batched) alongside p50/p95 CPU time; do not infer GPU speed from shape count. Run both before/after native benchmark. |
| Contract | Toggle hide-grid, verify no grid marks; drag snap/arrangement and node coordinates must be identical on candidate and pinned baseline for the same inputs. Inspect diff for no unrelated renderer or coordinate changes. |

Physical Windows review: record monitor scaling, application window size, exact HEAD, theme, zoom and pan; attach actual screenshots/recording at transition boundaries and compare equal viewport coverage. No screenshot is included here because a native GUI was not executed.

## Independent review of candidate snapshot

Reviewed earlier PR #1630 at `bf78370d98547ef48704357f56764a44c5c3ab11`: the production delta was restricted to the GRID documentation, the hide-grid-guarded call site, and new `src/canvas_grid.rs`. The candidate uses a dyadic lattice, background-to-dot smoothstep fade, at least two-physical-pixel diameter at supported desktop DPR, clip-aware enumeration, and a 128 × 128 axis cap. It retains antialiased circles (no pixel-center snapping or mesh batching); this avoids intentionally quantized pan movement, but cannot by itself establish absence of real flicker or CPU improvement.

The independently transcribed JS arithmetic model of that snapshot, checked against a direct world-index ceiling oracle on 10,000 seeded canvases (20,000 axis checks; viewport up to 7680 × 4320, pan up to ±10 million, zoom 0.1–2.5, DPR 0.5–3), reported zero phase/count/parity mismatches, maximum 13,572 candidate dot submissions (design ceiling 16,384). This was not native execution. Example Melt mode modeled counts, using the same logical viewport and pan as above:

| Viewport / zoom | Legacy | Candidate model |
| --- | ---: | ---: |
| 1280 × 800 / 0.10 | 0 | 2,814 |
| 1280 × 800 / 0.33 | 0 | 4,131 |
| 1280 × 800 / 1/3 | 16,000 | 4,000 |
| 1280 × 800 / 0.50 | 7,169 | 1,836 |
| 1280 × 800 / 1.00 | 1,836 | 1,836 |
| 1920 × 1080 / 1/3 | 32,400 | 2,040 |
| 3840 × 2160 / 1/3, pan (-4,6) | 129,600 | 2,040 |
| 3840 × 2160 / 1.00 | 14,400 | 3,600 |

The candidate draws at zooms where old rendering drew zero, so work increases there by design. The 4K cutoff case has 63.5× fewer modeled circles, not a measured 63.5× speedup. Recheck at the final candidate SHA: compare actual submitted shapes and paint/tessellation timings, look specifically at antialiasing fringe and clip edge behavior during fractional pans, and do not claim a GPU speed or flicker pass based on the analytical model. Do not modify the earlier PR from this independent branch.

## Coordination

#1630 was opened before this draft and takes precedence. Other layout/snap PRs (#891, #1132, #1579, #1582, #1584, #1585) and the 3D viewport PR (#1171) are independent. Integrate only once the earlier implementation's exact-head CI and visual evidence are reviewed. Do not merge this reference draft as if it implemented the production grid.
