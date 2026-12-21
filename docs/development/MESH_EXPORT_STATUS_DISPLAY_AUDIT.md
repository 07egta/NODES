# Mesh export state-display audit

Pinned main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. Scope: existing mesh export dialog only. Draft; do not merge.

## Findings and change

- `src/stl_export_ui.rs::check_row`: each severity was the same filled circle, with hue as its only explicit severity encoding. The row now paints a Japanese severity label (正常 / 警告 / エラー) in the existing color. Same title/detail is deliberately used in the display fixture so the test cannot rely on descriptions.
- Summary already conveyed severity in prose; add the same explicit prefix for scanning. Preserve the success limitation (self-intersection and minimum wall thickness not checked), error precedence, and export/repair flags. A source-analysis failure is labelled 検査未完了, not a successful inspection or necessarily a diagnosed geometry failure.
- The source radio controls already have a shape-based selected indicator. Retain them and add the compact post-control text 選択中：完成形 / 選択中：選択ノード, read after the radio interaction. No change to source matching, saved destination, file format, options or export behaviour.
- Adjacent dialog notification messages and global toasts, canvas selection/focus/ports, renderer axes, lock indicators, and palette definitions are out of scope. No claim of application-wide accessibility conformance.

## Coordination

Inspected #1652 (theme token contrast), #1654 (canvas diagnostic badges), #1661 (status bar), #1663 (focus), #1668 (fixed-node indicator), #1671 (XYZ overlay), #1115 (ports/status), #1486 (native accessibility), #1167/#1505 (manufacturing analysis), #1156/#1503 (print features), #1715/#1421 (STL format fixtures). None changes the mesh-export check-row presentation. #1170 touches the same file but its inspected patch only adds an explicit selected-export entry point and its own operation test; do not replace or duplicate it. The new fixture is in a dedicated submodule.

## Criteria and static contrast calculation

WCAG 2.2 1.4.1 (no hue-only state), 1.4.3 (ordinary text >= 4.5:1) and 1.4.11 (meaningful non-text cues >= 3:1) are used as reference criteria, not a native application conformance certification: https://www.w3.org/TR/WCAG22/

Calculated from existing opaque sRGB theme tokens against the actual configured window fill (not screenshot pixel measurements). Ratios are rounded here only for reporting; tests compare the unrounded number.

| Theme | normal | warning | error | selection text |
|---|---:|---:|---:|---:|
| Dark | 7.46 | 8.50 | 7.34 | 5.40 |
| Light | 6.17 | 6.27 | 6.85 | 6.15 |
| Melt | 5.89 | 8.94 | 6.10 | 5.93 |
| OLED | 10.38 | 11.00 | 9.27 | 9.43 |
| High contrast | 12.16 | 10.71 | 10.80 | 14.41 |

## Verification

`cargo test --locked --bin NODES export_status_display`

Three independent native egui RawInput fixtures: actual painted texts for all five themes, three severity summaries and unavailable analysis in Dark/Light with unchanged flags, both source choices in all five themes. The fixture uses the configured window fill and actual row/selection painters, not a new standalone widget. Contrast is evaluated on palette values; it does not certify glyph rasterization. Does not cover click/drag sequences, physical Windows DPI, narrow dialog wrapping, or real color-vision user testing. Check these in the actual Windows app before release.

The connector-only environment cannot clone or run the Rust workspace locally. Exact-head Actions results must be recorded separately; do not claim the Rust fixtures passed until CI reports them.
