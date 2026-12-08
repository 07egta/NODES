# Cursor-anchored canvas zoom input (2026-12-08)

Base: `54b8034b38e25038460ccc14e0ae30952ddf6565`. Scope: pointer zoom input routing and independent coordinate fixtures; do not merge this Draft automatically.

## Source audit and decisions

- NODES pins egui 0.33.3. [InputState source](https://github.com/emilk/egui/blob/0.33.3/crates/egui/src/input_state/mod.rs) separates ordinary `smooth_scroll_delta` from Ctrl/Cmd-wheel and native `Event::Zoom`, which contribute to `zoom_delta()`. Command-wheel can therefore have zero ordinary scroll. The previous canvas skipped the zoom factor when command was held, and skipped it completely in Standard/Mouse.
- Preserve the existing unmodified vertical wheel sensitivity (0.002 log-scale per point) for Standard/Mouse, and the existing two-finger pan block for Trackpad. In Trackpad, ordinary smooth scroll is never reinterpreted as zoom on a modifier transition. Consume the egui zoom factor for all presets, including the modifier-release smoothing tail. Combine independent channels once in log space.
- Use the current canvas rect and logical pointer; reject outside/invalid input and outward pointer gestures already at 0.1 or 2.5. No new DPI conversion, no change to `zoom_about`, panning, keyboard shortcuts, persisted schema, 3D camera, virtualization, or rendering. The existing 10^7 pan cap can prevent exact anchoring at extreme positions.
- Coordination: #997 owns common zoom saturation/invalid guard and pan/drag behavior; this change does not edit that transform. #1214 owns general HiDPI painting/selection and arithmetic-only matrix. #1610 owns output wire coordinates. This PR adds only pointer input routing and a separate fixture. Shared canvas source requires integration review; #997's adjacent input hunk may need reconciliation.

## Regression fixtures

`cargo test --locked --bin NODES pointer_zoom_`

1. Independent world oracle, explicit [70,220] world and [12.5,-75] pan for 1.25x, all three presets, isolated and simultaneous ordinary/gesture channels.
2. Forty reciprocal 1.25/0.8 cycles per corner, actual upper/lower clamp crossings, repeated saturated gestures, reverse direction, forward/inverse error <0.1 physical pixel for these bounded fixtures.
3. Neutral, invalid factors and outside/NaN pointer do not mutate transform.
4. Real GraphCanvas through egui RawInput, native scale 100/125/150/200/100%, pixel-rounded near-edge cursor, reciprocal pinch, command-wheel, off-canvas suppression. Expected command-wheel factor uses the pinned egui default 1/200. No global setting mutation.

## Validation limitations

Local rustc/cargo/rustfmt and direct git network unavailable in this session. Headless fixtures are authored, not claimed run locally. Existing Check workflow runs formatting, strict Clippy and all-target tests. Verify the exact PR head and jobs before accepting. Physical Windows trackpad and mixed-monitor DPI transitions remain unverified. Manual acceptance: verify two-finger pan, native pinch and Ctrl-wheel, release Ctrl during smooth scroll, wheel at each edge, limits and reverse direction, crossing 100/125/150/200% monitors. Record commit, Windows build, device and physical pixel error. Do not infer OS event delivery or absence of hardware regressions from synthetic events.
