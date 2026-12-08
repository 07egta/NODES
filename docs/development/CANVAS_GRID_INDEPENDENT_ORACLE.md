# Background grid: independent oracle and workload review

This is a **validation-only handoff** for the earlier #1630, not a second implementation. Base `54b8034b38e25038460ccc14e0ae30952ddf6565`. The source reviewed is [canvas.rs at the base](https://github.com/07egta/NODES/blob/54b8034b38e25038460ccc14e0ae30952ddf6565/src/canvas.rs#L1117-L1133), plus theme.rs. #1630 and #1632 were found on the immediate post-declaration recheck. The earlier #1630 owns production changes. Do not merge competing implementations; this record deliberately has a separate path.

## Baseline audit

- `GRID = 24` world units. Old display spacing is `24 * zoom`. It abruptly becomes completely invisible below 8 logical points (roughly 33.3% zoom).
- Each visible center submits one radius-0.8 logical-point circle. Pan uses Euclidean remainder of the logical spacing; there is no viewport-dependent point budget or explicit physical-pixel alignment. Real flicker and frame time require GUI measurement.
- Existing theme colors on black: OLED RGB(38,38,42), contrast 1.3931:1; high contrast RGB(78,78,78), contrast 2.5237:1 (sRGB relative luminance, full opacity). These are decorative marks, not text; do not impose a text WCAG contrast threshold. Ensure faded marks never exceed the theme's full grid color or invert the mode hierarchy.
- No changes to GRID, snap, alignment, camera, transforms, minimap, shared renderer, or persistence. Do not turn dots into continuous thin lines merely because the task refers to line density.

## Independent reference policy (illustrative, not #1630 code)

Use f64 for calculations and f32 input zoom/pan. For logical viewport width W and height H, and positive finite DPR d:

1. L = max(16, W/120, H/120, 4/d); s = 24 * zoom. Double s until s >= L. This is a possible budget policy, not a mandatory visual style.
2. Fine opacity a = smoothstep(clamp(2*(s/L-1),0,1)); even/even lattice indices are the coarse grid and stay full opacity. At a doubling boundary, old fine and new coarse centers coincide, and new fine centers start transparent. No duplicate coarse marks.
3. Independent coordinate oracle: for each axis, enumerate integers k in [ceil(-pan/s), ceil((extent-pan)/s)); center = pan + k*s. The world origin remains the anchor. Implementations may use modulo instead; compare with the integer oracle, not with another copy of modulo.
4. Add the viewport origin to the center before DPI rounding. For a representative square-dot design use physical side max(1, round(1.6*d)); round the left/top to integer physical pixels, derive right/bottom from the integer side, and convert to logical points only afterward. Clip to the canvas. Other antialiased mark designs are acceptable if stable; do not require square dots if #1630 chooses circles.
5. A reference bound is 121*121 = 14,641 candidate centers; if the actual implementation uses a different cap, record and verify its declared bound. No assumption about actual GPU draw calls follows from center count.

### Analytic display fixtures

Viewport is 96x72 logical points, origin (13.375,9.125), pan (-7,5), DPR 1.25. Positions below are *local unsnapped centers*, before adding viewport origin and display-only pixel rounding.

| Zoom | Reference spacing | X local | Y local | Fine alpha |
| --- | ---: | --- | --- | ---: |
| 25% | 24 | 17,41,65,89 | 5,29,53 | 1 |
| 75% | 18 | 11,29,47,65,83 | 5,23,41,59 | 0.15625 |
| 100% | 24 | 17,41,65,89 | 5,29,53 | 1 |
| 250% | 60 | 53 | 5,65 | 1 |

At 75%, coarse X = 29,65 and coarse Y = 5,41; 4 coarse marks, 16 faded fine marks, no overdraw. At 100% and pan (9,999,999,-9,999,999), X = 15,39,63,87; Y = 9,33,57. At the 16-point LOD boundary (small viewport), compare exact s = 16*(1-epsilon), 16, 16*(1+epsilon); the limiting coarse grid has spacing 32, and newly added fine marks fade from zero. Never assert pixel identity between genuinely different pans/zooms. Permit a half-physical-pixel display-only center quantization; verify that node coordinates and snap results stay unchanged.

For DPR 1, 1.25, 1.5, 2, 2.5: use a fractional viewport origin and the same world point at each scale. Verify physical dot width/height, phase and clip. Include a one-pixel canvas, empty/negative rectangle, non-finite pan/zoom/DPR and hidden grid (no grid primitives, no infinite loops). Check left/top inclusion, right/bottom exclusion for centers and clipping of any half-visible edge dots. At normal DPI and zoom, verify hide/show and OLED/high-contrast modes; no UI settings changes are needed.

### Independently executed model

Python standard-library model (not Rust or egui). Seed 20261208; 10,000 random viewports (1..7680 by 1..4320), zoom uniform 0.1..2.5, pans uniform +/-1e7 cast to f32, DPR sampled from 1/1.25/1.5/2/2.5. Compared modulo-based first center and parity with independent integer-k enumeration. **20,000 axes / 1,125,304 centers / 2,250,608 physical edges; zero assertion failures** (center tolerance 1e-8 logical points, physical edge error <0.01 physical px after f32 conversion, <=121 per axis). These results verify the reference policy only; no target implementation had been committed to #1630 at initial inspection.

Old workload uses f32 repeated increments (including the old 8-point cutoff). New workload is the reference center count including all positive-opacity fine marks, even when opacity would round to zero in a real renderer. Viewport origin/pan zero, DPR 1:

| Logical viewport | Zoom | Old centers | Reference centers |
| --- | ---: | ---: | ---: |
| 1280x800 | 32% | 0 | 1,134 |
| 1280x800 | 34% | 15,543 | 3,950 |
| 1920x1080 | 10% | 0 | 5,700 |
| 1920x1080 | 34% | 31,388 | 7,906 |
| 1920x1080 | 50% | 14,400 | 3,600 |
| 1920x1080 | 100% | 3,600 | 3,600 |
| 3840x2160 | 34% | 124,815 | 7,906 |
| 3840x2160 | 50% | 57,600 | 3,600 |
| 3840x2160 | 100% | 14,400 | 3,600 |
| 3840x2160 | 250% | 2,304 | 2,304 |

CPU **center-list construction only**, Python single-container timing, median of five batches of 80 frames; pan at frame j = (-3.125*j, 1.375*j). Times in ms/frame; old f32 rounding through struct pack/unpack has model overhead not representative of Rust. No GPU, egui tessellation, actual frame timing, or speedup claim:

| Logical viewport | Zoom | Old ms | Reference ms |
| --- | ---: | ---: | ---: |
| 1280x800 | 34% | 1.0353 | 0.3492 |
| 1920x1080 | 50% | 1.1216 | 0.2495 |
| 1920x1080 | 100% | 0.1642 | 0.2353 |
| 3840x2160 | 34% | 10.5462 | 0.5698 |
| 3840x2160 | 100% | 0.8108 | 0.1947 |
| 1920x1080 | 10% | 0.0006 | 0.3863 |

At 10% this policy deliberately does more work because the old grid was absent; at 100% 1080p, the reference model is slower despite identical counts. Avoid blanket improvement claims.

### Reproduce the center-count fixture

The following independent standard-library Python excerpt documents the numerical oracle, not shipped code or an app dependency:

```python
import math, struct
f32 = lambda x: struct.unpack("f", struct.pack("f", x))[0]

def old_axis(n, p, s):
    if s < 8:
        return []
    out, x = [], f32(p % s)
    while x < n:
        out.append(x)
        x = f32(x + s)
    return out

def oracle_axis(n, p, s):
    return [(p + k*s, k % 2 == 0)
            for k in range(math.ceil(-p/s), math.ceil((n-p)/s))]

def plan(w, h, z, d):
    limit = max(16., w/120, h/120, 4/d)
    s = 24*f32(z)
    while s < limit:
        s *= 2
    t = min(1., max(0., 2*(s/limit-1)))
    return s, t*t*(3-2*t)

def counts(w, h, z, p=(0., 0.), d=1.):
    old = f32(24*f32(z))
    baseline = len(old_axis(w, p[0], old))*len(old_axis(h, p[1], old))
    s, a = plan(w, h, z, d)
    xs, ys = oracle_axis(w, p[0], s), oracle_axis(h, p[1], s)
    reference = sum(a > 0 or (mx and my) for _, mx in xs for _, my in ys)
    return baseline, reference

for w, h in [(1280, 800), (1920, 1080), (3840, 2160)]:
    for z in [.1, .25, .32, .34, .5, .75, 1., 2.5]:
        print(w, h, z, counts(w, h, z))
```

## Actual implementation handoff and acceptance

Read #1630's final patch rather than assuming it implements the reference policy. Check its selected lattice step, monotonic fades, full-opacity theme contrast, DPI/clip stability, max workload, and native fixture coverage. Compare production center counts/mesh vertices, indices, paint shapes and CPU tessellation on the same viewport/zoom/pan/DPR matrix; shape count is not necessarily GPU draw-call count. Use release Rust benchmark with warmup, same head and baseline, median/p95, no hard wall-clock assertion in CI. Report actual timings separately from these model figures.

On Windows, test 10%, 25%, near 33%, 50%, 75%, 100%, 250% and all actual LOD boundaries; pan slowly, zoom repeatedly across boundaries, change 100/125/150/200% monitor scaling, use high-contrast/OLED, and toggle the grid. Confirm no full-grid flash, no conspicuous thin-mark shimmer, stable world phase, clipping, and unchanged snap/arrange. Record a real screenshot/recording and frame timing. Native Rust and GUI were not available here; Check on the exact production head is still required. No merge.

## Review of #1630's implementation snapshot

Reviewed [candidate bf78370d98547ef48704357f56764a44c5c3ab11](https://github.com/07egta/NODES/tree/bf78370d98547ef48704357f56764a44c5c3ab11) (specifically `src/canvas.rs` and `src/canvas_grid.rs`). This is not necessarily its final head.

- The actual candidate uses 12 logical points, 8 physical pixels, and 127 intervals per axis for the minimum step. It uses the full canvas (not the current clip) for density. It blends RGB toward the background, skips quantized-invisible fine dots by doubling the step, preserves parity through a coarse-period remainder, and caps each axis at 128 centers (16,384 maximum). The production code retains anti-aliased circles, radius max(0.8,1/max(DPR,0.5)), rather than the illustrative square/pixel-rounding policy above. No rounding of pan or coordinates was introduced.
- Independent **candidate-formula model** (not running Rust): seed 1630, 10,000 cases, randomized fractional rectangle origins, sizes up to 7680x4320, clipped subrectangles, f32 pans +/-1e7, zoom 0.1..2.5, DPR 0.5/1/1.25/1.5/2/3/4, representative dark/light color pairs. Compared the candidate's coarse-period modulo against independent integer-k enumeration: 20,000 full axes, 20,000 clipped axes, 1,117,321 full centers; zero count/parity/coordinate mismatches at 0.001 logical-point tolerance (observed max f32 coordinate error 0); max observed candidate workload 14,161 centers. Clip changes did not change chosen step, color or radius in this matrix. This is formula verification, not a Rust test or actual rendering.
- For the actual candidate at zero pan, OLED and DPR 1, 1920x1080 / 34%: 7,906 centers and minor RGB(1,1,1); 50%: 3,600 and RGB(24,24,26); 100%: 3,600 and RGB(24,24,26). 3840x2160 / 34%: 7,906; 50% and 100%: 3,600 each. At 100% 1920x1080, the candidate leaves coarse dots full and dims fine dots vs the old full-opacity grid. Actual contrast suitability is a visual review decision.
- **Remaining concern:** the snapshot calls `painter.circle_filled` separately for each dot; it does not batch into one mesh. The count bound and skipped invisible dots reduce work at small zoom on large canvases, but per-dot shape/tessellation overhead remains. Do not claim fewer GPU draw calls or native speedup. Measure actual native CPU paint and tessellation before deciding whether a canvas-local mesh is justified.
- **Remaining concern:** the snapshot deliberately does not pixel-align dots, to avoid visible pan jumps. Radius floor and antialiasing may reduce shimmer but do not prove it. Compare slow fractional-pixel pans/zoom across 100/125/150/200% DPI, recording the actual frames. Pixel-snapping is only an alternative if the observed shimmer warrants it and node positions remain unchanged.
- Existing tests cover threshold/color, clipped phase, DPI/budget, invalid values. Add an integrated hide/show fixture or manual evidence; ensure equality at clip edges is interpreted consistently (half-open center interval, tangent circles at the expanded boundary may have no visible coverage). Run fmt, Clippy and native tests on the final head; these have not run locally. Preserve the earlier PR's implementation ownership.
