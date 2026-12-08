# NODES visual regression baseline (independent UI fixture)

Source baseline (main at task start): `54b8034b38e25038460ccc14e0ae30952ddf6565`.

## Scope and status

- Native UI fixtures run the existing `egui::Context::run` + `eframe::Frame::_new_kittest` route. They paint the existing application (no replacement visual widget, no dependency on concurrent PRs).
- Cases cover node canvas, legacy `PointComponent` multi-output presentation (existing point-coordinate breakout, **not** a claim that the experimental typed-port editor is integrated), panels, the shortcuts dialog/menu affordance, Dark and Light.
- Matrix sizes: 960x640, 1280x800, 1440x900 logical points. DPI: 100%, 125%, 150%, 200%, using `ViewportInfo.native_pixels_per_point`; zoom stays 1.
- The app already bundles `assets/MorphletJP.ttf` and uses `theme::configure`, so the fixture uses the same bundled font rather than an OS font. Run the baseline in pinned Linux runner/toolchain and record OS/egui version.
- The Rust tests assert painted primitives and expected native labels. **These are shape/text contract tests, not exact pixel image comparisons.** Do not label a successful Rust test as a successful screenshot diff.

## Reproducible PNG baseline comparison contract

Future reference images must be captured from this *exact* source SHA, using a fixed OS/graphics driver, font bytes (SHA-256), screen dimensions, DPI, theme, locale `ja-JP`, and deterministic data. Remove any time-dependent element and ensure an idle frame before capture. Do not generate reference images from a different source revision or accept them automatically on CI failure.

The separate `scripts/compare_visual_baselines.py` utility compares actual PNGs against committed, reviewed references. It rejects missing cases, missing images, wrong dimensions, invalid manifests and mismatched metadata; produces machine-readable metrics; and fails on differences exceeding the per-case budget. Default allowed differing pixels are **zero**. Nonzero budgets must be explicitly reviewed and justified in a changed manifest; never silently rebaseline. Diff overlays should be uploaded as CI artifacts when images are available.

## Required checks and limitations

`cargo test --bin NODES visual_regression_tests --locked` checks the native frame fixture on target SHA. `python3 scripts/compare_visual_baselines.py --self-test` checks comparator error handling; `python3 scripts/compare_visual_baselines.py --manifest tests/visual/baselines.json --actual tests/visual/actual` is the strict image gate and MUST FAIL until reviewed screenshots exist. It is deliberately separate from the CI smoke check rather than silently skipping unimplemented capture.

Native GPU/window-manager screenshots, cross-OS font rasterization and actual image-baseline comparisons remain **NOT EXECUTED** unless the CI artifacts demonstrate capture + comparison at a matching SHA. A passing fixture/compare self-test alone does not establish that desktop pixels match.
