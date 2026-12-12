# Legacy Dark canvas color audit — 2026-12-09

Base: `ce63f51c848f4d91eea199396165a292f2e11f2d` (main at start). Scope: `Mode::Dark` only, not Melt, OLED, HighContrast, Light or theme switching.

Existing [#1652](https://github.com/07egta/NODES/pull/1652) owns the overlapping palette changes, including Light. Its inspected head is `adb4127dd9ca530cc4cedbfe62b7bf740862d6bc`. Do not duplicate its production changes or merge it blindly: it changes Light, which this task excludes. The independent fixture instead checks actual source paint routes for regular/off/selected cards and reroute outlines, semantic panel surfaces, and text tokens; no production files changed. #1663 owns focus, #1654 diagnostic badges, #1668 fixed-state indicator, #1677 visual baseline infrastructure; those remain out of scope.

## Reproduction

`cargo test --locked --test legacy_dark_canvas_color_audit -- --nocapture`

`cargo test --locked --test legacy_dark_canvas_color_audit dark_canvas_boundary_acceptance -- --ignored --nocapture`

The latter is deliberately ignored in normal CI while six weak boundary pairs remain on main; run it explicitly to assess integration. It is expected to fail on the base and should pass after a suitable Dark-only correction. Do not treat an ignored test as a pass. The source anchor test will require review if paint routing or palette structure changes.

Independent calculation in JavaScript from the exact fetched source RGB values (13 tokens in each SHA). Opaque sRGB relative luminance with WCAG-style 4.5:1 text / 3:1 functional boundary targets; these are audit thresholds, not an app accessibility certification. The source anchors were independently matched (7 canvas, 3 mode-routing, 4 panel fill anchors). Rust, native egui rasterization and Windows GUI were not available locally.

| Pair | Main | #1652 Dark | Target |
|---|---:|---:|---:|
| Body / panel | 12.217 | 12.217 | 4.5 |
| Body / toolbar | 11.320 | 11.320 | 4.5 |
| Muted / status | 6.140 | 8.290 | 4.5 |
| Muted / workspace | 5.544 | 7.485 | 4.5 |
| Body / card | 10.455 | 10.455 | 4.5 |
| Muted / off card | 5.669 | 7.654 | 4.5 |
| Divider / panel | 1.687 | 4.155 | 3 |
| Divider / card | 1.444 | 3.556 | 3 |
| Divider / off card | 1.683 | 4.146 | 3 |
| Card border / canvas | 2.045 | 4.757 | 3 |
| Card border / card | 1.586 | 3.690 | 3 |
| Card border / off card | 1.850 | 4.302 | 3 |
| Selected outline / canvas | 8.652 | 8.652 | 3 |
| Selected outline / card | 6.711 | 6.711 | 3 |
| Selected outline / off card | 7.824 | 7.824 | 3 |
| Error outline / canvas | 8.514 | 9.449 | 3 |
| Error outline / card | 6.604 | 7.330 | 3 |

All 11 text/selected/error pairs meet the chosen targets at baseline; all six functional-boundary pairs fall below them. #1652 candidate Dark values meet all 17 thresholds numerically, but are not native runtime evidence. Not all decorative lines need a WCAG 3:1 contrast.

Surface contrast alone (descriptive, not normative): card/canvas 1.289, off card/card 1.166, panel/workspace 1.025; unchanged by #1652. A selected node and reroute use 2pt rather than 1pt borders in the current paint path. Off-state fill and text differ but the off-state action text is only in the context menu; the surface distinction is weak. A disabled component is exempt from WCAG non-text contrast; do not infer state recognizability solely from the text-on-off-card ratio. Header tint (0.18/0.06 gamma multiplication), alpha compositing, grid, focus, actual widget disabled opacity, thin strokes/antialiasing, zoom and platform rasterization are not covered by these opaque-pair calculations. Check full, header and overview zoom, ordinary/disabled/selected/selected-disabled and reroute states, and panel separators on physical Windows before acceptance.

## Existing candidate CI

At the inspected #1652 head, [Check](https://github.com/07egta/NODES/actions/runs/48044349528) and [Legacy theme contrast fixture](https://github.com/07egta/NODES/actions/runs/48044349693) both failed at formatting; subsequent checks/tests skipped (Windows skipped in Check). Do not attribute a successful runtime fixture to this head. Preserve the Dark-only scope when coordinating the eventual correction with #1652.

No changes to palette, Light or switch infrastructure in this audit. Draft; no merge. Independent color fixture in `tests/legacy_dark_canvas_color_audit.rs`; verify its own head separately from #1652 and main. AI-generated: ChatGPT.
