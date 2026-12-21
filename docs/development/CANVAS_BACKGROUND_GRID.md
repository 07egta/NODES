# ノードキャンバスの背景グリッド / Canvas background grid

Draft, display only. Base `54b8034b38e25038460ccc14e0ae30952ddf6565`.
The 24-world-unit snap constant, snap operations, alignment, coordinate conversion,
navigation, theme definitions and common renderer are unchanged. Existing display
toggle and antialiased circular dot appearance are retained; no thin line grid is introduced.

## Display policy

- Select a power-of-two multiple of the projected 24-unit world spacing. At
  ordinary DPI use at least 12 logical points and 8 physical pixels. Widen the
  threshold for large canvases to keep at most 128 dots per axis (16,384 total).
- Even/even lattice points keep the existing theme dot color; interleaved points
  fade between the background and dot color with smoothstep as the spacing
  grows from one to two times the threshold. At a level transition the old
  lattice is precisely the next coarse lattice, up to coordinate rounding.
  Skip a fully invisible fine level instead of submitting invisible dots.
- Use the same world-origin phase even when a clip changes; calculate phase
  with f64, not cumulative f32 addition. Include the antialias fringe in clip
  culling. No independent re-anchoring at a clip edge.
- Retain egui antialiased circles and fractional centers; at DPI 0.5–4.0 use
  radius max(0.8 logical points, 1 physical pixel). This avoids making dots
  subpixel-sized during zoom. No claim that subpixel motion, display scaling or
  GPU sampling can never shimmer. The finest visible spacing is not a new snap size.

## Executed independent work-count model

Independent Python binary64 reference with f32 inputs/positions and legacy f32
increment loop. This is not native Rust execution. At fixed viewport origin
(0,0), pan (3,-5), DPI 1, Melt palette:

| Logical viewport | Zoom | Legacy dot submissions | Adaptive dot submissions |
|---|---:|---:|---:|
| 1280×800 | 15% | 0 | 4895 |
| 1280×800 | 25% | 0 | 1782 |
| 1280×800 | 35% | 14535 | 3619 |
| 1280×800 | 50% | 7169 | 1782 |
| 1280×800 | 75% | 3124 | 3124 |
| 1280×800 | 100% | 1782 | 1782 |
| 1280×800 | 200% | 432 | 432 |
| 3840×2160 | 35% | 117449 | 7360 |
| 3840×2160 | 50% | 57600 | 3600 |
| 3840×2160 | 100% | 14400 | 3600 |

The former hidden-grid zoom levels deliberately gain a visible background, and
may therefore cost more than the legacy zero-dot case. At 35% and 1280×800 the
model count is about 75% lower, not a measured FPS or CPU-time improvement.
The reference passed exact transition/phase, midpoint contrast and clipping
checks and 600 seeded random cases (seed 1630, viewport sizes up to 7680×4320,
pan up to ±1e7, zoom 0.001–10, DPI 0.5–4); maximum observed count 11,730.
An initial reference clipping-boundary mismatch led to explicit half-open
center bounds and an added one-pixel antialias fringe.

## Native fixtures and benchmark

```sh
cargo test --locked --bin NODES background_grid
cargo test --release --locked --bin NODES benchmark_background_grid -- --ignored --nocapture
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

Regular tests cover the actual canvas circle shapes and tessellation, show/hide,
expected phase at 25/50/100%, unchanged project pan and zoom; pure grid tests
cover a level boundary, negative pan/clip, all five theme palettes, seven DPI
values, nine zoom values, bounded work and invalid inputs. The opt-in paired
benchmark uses the actual old/new paint loops plus egui CPU tessellation,
identical viewport, zoom and fractional pan sequences, six warm-up frames
and thirty measured frames per row. It reports p50/p95 CPU milliseconds and
shape submissions; no hard timing threshold, GPU or presentation FPS claim.

## Manual Windows acceptance (not yet performed)

1. Open a graph and an empty canvas. Sweep zoom 15%, 25%, 33–36%, 49–51%,
   75%, 100%, 200%; slowly cross transitions in both directions. Check that
   coarse dots remain anchored and intermediate dots fade without an abrupt flash.
2. Pan by small increments and scroll across screen edges, at 100%, 125%,
   150%, 200% DPI; check clipping and flicker with video at native refresh.
   Switch between all five themes and the grid visibility toggle.
3. Repeat in a dense graph and at 4K; compare frame times with the old version.
   Verify snap and alignment still use 24 world units even when a coarser
   display subset is visible. Do not interpret the displayed LOD as snap spacing.
4. Attach real desktop screenshots/video and CPU benchmark output to the PR
   before marking ready; inspect the final head's Linux and Windows Check.

Local container has no Rust/Cargo/rustfmt and cannot resolve github.com for
checkout. No native compile, formatting, Clippy, tests, benchmark or desktop
visual pass is claimed. Existing Check is triggered by the Draft PR.
Parallel #1632 owns an independent baseline/audit only; #1631 owns navigation;
selection layout/snap PRs remain independent. Do not merge.
