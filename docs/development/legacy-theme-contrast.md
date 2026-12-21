# Legacy Dark / Light contrast audit

Baseline: `main` at `54b8034b38e25038460ccc14e0ae30952ddf6565`.
Only the existing `src/theme.rs` palette and egui visual-state tokens change. Melt, OLED, HighContrast, drawing, structure, event routing and shortcuts are deliberately unchanged.

## Acceptance

- WCAG 2.x relative luminance: 4.5:1 for ordinary body/muted/disabled/error labels; 3:1 for component boundaries.
- `cargo test --locked legacy_dark_light_contrast_fixtures -- --nocapture` checks the *live* egui style and semantic colors for both legacy modes, including inactive/hovered widgets.
- Active and open widgets also have a thicker outline. Existing enabled/disabled behavior, node error labels/icons, tooltips and port type shapes remain non-color cues. Changing theme tokens alone does **not** guarantee every custom-painted application state is accessible; actual screen-reader and color-vision tests are still required.
- Before/after comparison is a **token-derived schematic**, not a captured application screenshot. Screenshot and Windows DPI checks remain manual follow-up.

## Current checked semantic pairs (approximate WCAG ratios)

| Pair | Dark | Light | Minimum |
| --- | ---: | ---: | ---: |
| Body / panel | 12.22 | 12.44 | 4.5 |
| Muted / panel | 7.67 | 6.02 | 4.5 |
| Muted / disabled card | 7.65 | 5.27 | 4.5 |
| Error / error surface | 6.48 | 5.86 | 4.5 |
| Accent / card | 6.71 | 6.21 | 4.5 |
| Border / card | 3.69 | 3.40 | 3.0 |
| Border / panel | 4.31 | 3.31 | 3.0 |

CI test executes against exact PR head; do not infer success from earlier SHA. Full `Check` workflow also runs automatically on Draft PRs. Review any new conflicts with active accessibility PR #1151 before merging. No merge in this task.

![Token-derived comparison](legacy-theme-contrast-comparison.svg)
