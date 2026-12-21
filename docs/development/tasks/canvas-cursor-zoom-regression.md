# Canvas cursor zoom regression (2026-12-08)

Base: `ce63f51c848f4d91eea199396165a292f2e11f2d` (2026-12-09 update; earlier base `54b8034b38e25038460ccc14e0ae30952ddf6565`). Scope: node canvas only. Related test-only PR #1214; no edits to its numeric test file, the 3D camera, pan gesture handling, virtualization, UI scale settings, project model or workflows.

## Root causes and decisions

- egui 0.33.3 InputState routes Ctrl/Cmd-wheel to zoom_delta rather than smooth_scroll_delta. Trackpad formerly skipped zoom_delta while command was held and could drop part of its smoothed gesture. See https://github.com/emilk/egui/blob/0.33.3/crates/egui/src/input_state/mod.rs (MouseWheel handling and zoom_factor_delta).
- Trackpad now uses the positive finite egui zoom factor once, including its smoothed tail. Plain two-finger scroll still follows the unchanged pan branch. Standard/Mouse retain ordinary wheel sensitivity (0.002 per logical scroll point). No new Ctrl/Cmd-wheel assignment for those presets.
- Actual zoom remains in [0.1, 2.5], with the existing +/-500 scroll-step and +/-1e7 pan bounds. If the ideal pan exceeds the existing bounds, reject the whole zoom step instead of clamping one axis and losing the anchor. This deliberately favors cursor stability over zoom progression for extreme coordinates. Persisted f32 values still limit precision. At a saturated or rounded-to-identical zoom, leave both fields untouched.
- In logical points: screen = rect.min + pan + world * zoom. With local = pointer - rect.min and ratio = next_zoom / previous_zoom, new_pan = local + (old_pan - local) * ratio. Compute intermediate coordinates in f64, then round once. No additional DPI multiplication. Keyboard zoom remains centered; the pointer path requires the current rect and keeps existing hover, minimap and keyboard-focus gating.

## Fixtures

Run `cargo test --locked --bin NODES cursor_zoom_tests`. Existing Check workflow also runs formatting, Clippy, all targets and Linux/Windows builds. Seven tests cover known screen/world coordinates (137,129) -> (120,75) with expected pan (-80,-2.5) at 1.5x, 64 wheel round trips at four corners/center for Standard/Mouse, clamped zoom/reversal and bit-stable saturation, invalid and outside input and pan bound, real egui Ctrl-wheel and modifier-release smoothing, plain-scroll non-zoom routing, real pinch events over native 100/125/150/200/100% transitions. Coordinate tolerance is <0.02 physical pixels in the ordinary-size fixture; the large pan bound is checked separately. A new independent f64 inverse/forward oracle covers 5 pans × 5 starting scales × 5 anchor locations × 9 steps (1,125 checks), requires exact no-op for infeasible steps or saturation and <=0.50001 logical point per axis from f32 pan rounding. It is not a native GUI pixel measurement.

The egui event tests exercise the production zoom routing helper with actual InputState, not the native OS driver or the entire GraphCanvas UI. Native trackpad gestures, mixed-monitor transition timing, minimap/overlay focus gating and physical wheel response still require Windows GUI verification. Local Rust toolchain unavailable in this environment; CI status must be verified on the PR head, not inferred from base or previous PRs.

## Native manual matrix (not executed)

1. Standard and Mouse: wheel in/out at each canvas corner and a known node port; ensure cursor anchor is stable, including after 20 reversals.
2. Trackpad: plain two-finger pan remains as before; Ctrl-scroll and pinch zoom around the cursor, including releasing Ctrl before smoothing ends. No duplicate zoom from the plain-scroll channel.
3. Repeatedly push min/max then reverse; no jump while saturated. Hover outside canvas and over minimap; no canvas zoom.
4. Move the same window across 100/125/150/200% displays, then back; repeat in-window wheel and pinch at the new pointer position. Check graph scale separately from application UI scale.

## Current-main follow-up (2026-12-09)
- Reuse the earliest cursor-zoom Draft #1631; do not create a competing implementation. The three old canvas hunks applied uniquely to pinned main. Preserve original history with a non-force two-parent update of this branch only. #1634 owns all-preset gesture routing and #997 owns captured gestures; reconcile their overlapping hunks before integration. #1964 already documents the pan-boundary counterexample. No other PR branches, DPI settings, 3D viewport, project schema or workflow changes.
- Historical Check 48043741050 failed only at formatting (five long calls and one short rect initializer in the test module); Rust checks/tests and Windows were skipped. Apply the specific reported formatting changes, but do not claim new fmt success without CI.
- Independent JS Math.fround model: 1,125 step comparisons, 300 infeasible steps rejected, worst ideal-anchor per-axis error 0.497277 logical points; the old clamped model reached 17,184,019.85 points in the same matrix. These are model results, not Rust or native GUI tests. Local cargo/rustfmt unavailable and git DNS failed. Current CI must be inspected on the updated candidate; do not merge.
