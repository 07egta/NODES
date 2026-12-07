# Desktop DPI and accessibility

Base: `7873f09f3c090fc8085627d0319a31f32060191e` (main at initial audit and recheck).

Refs #208, #684 (partial). Existing #240, #189, #248 already address theme and user zoom; #834 addresses the node shelf, #807 and #884 address palettes, #1013 handles shortcut focus guards and #1021 the inspector. This increment targets toolbar, library label layout, panel visibility, theme focus and the existing help scale control. No dependency on unmerged PRs; no renderer, canvas gesture, translation, geometry, project format or shelf-internal changes.

## Before / after

![Illustrative comparison, not a screenshot](hidpi-toolbar-comparison.svg)

The illustration above is a schematic of the source-level layout difference, **not a captured Windows screen**. Coordinates and control widths in it are not measured GUI data.

| Area | Baseline | Candidate |
| --- | --- | --- |
| Top toolbar | 44-point fixed bar; two independent opposing layouts with the same max rectangle | One wrapping flow; compact icons at lower widths; panel grows and requests another frame when needed; project name accessible from File menu |
| Library | Ten-character label cut-off regardless of font width; reset button assumed fixed width | Full label wraps at the actual row width; reset width measured with theme font; favorite targets at least 28 logical points |
| Compact workspace | Auto-hide library below 850 points; button reflected saved rather than visible state | Actual visible state on button; explicit library click can switch 3D off; automatic resize does not change preferences |
| Short windows | Shelf shown in non-Easy mode regardless of remaining height | Shelf is temporarily suppressed below 320 points of remaining height; node search/toolbar remain available |
| Preview | Minimum 48-point height even when less space remains | Reserve at most available height; existing viewport already handles sub-2-point areas |
| Theme controls | Shared 40 × 26 points; Melt-only explicit custom focus ring | Shared 40 × 28 points (high contrast retains 40 × 30); toolbar outline in every theme, selected state also underlined |
| Display size | 0.85–1.35 app zoom, commit on release | Same range/commit behavior, reset to 1.0 and separate native/effective percentage display |
| Japanese font | Bundled Source font fallback in both families | Preserve bundled offline fallback; add glyph-availability regression checks; no claim that rare or arbitrary Unicode is covered |

## DPI and window-size matrix

Windows native DPI is already supplied by eframe/egui. Keep the application zoom distinct: effective pixels per point = native pixels per point × user zoom. Never multiply font sizes or hit rects again. Table below assumes app zoom 1.0; client size excludes OS decoration/taskbar. Rounded logical dimensions are calculated, not native measurements.

| Native DPI | 1366×768 px | 1920×1080 px | 3840×2160 px | 28-pt icon hit width |
| --- | --- | --- | --- | --- |
| 100% | 1366×768 | 1920×1080 | 3840×2160 | 28 px |
| 125% | 1093×614 | 1536×864 | 3072×1728 | 35 px |
| 150% | 911×512 | 1280×720 | 2560×1440 | 42 px |
| 175% | 781×439 | 1097×617 | 2194×1234 | 49 px |
| 200% | 683×384 | 960×540 | 1920×1080 | 56 px |

Headless toolbar test covers all 15 combinations and returning from 200% to 100% in the same context. It injects native DPI, paints the actual toolbar twice and checks the button rectangles are within the viewport and painter clip and do not overlap. Additional user zoom and mixed-monitor behavior require native testing.

## Source-token contrast calculations

Calculated independently from exact sRGB constants in `src/theme.rs`, using sRGB linearization and relative luminance (Lmax + 0.05)/(Lmin + 0.05). Values rounded to two decimals; body/muted columns are the minimum over panel, card, toolbar and status backgrounds. Selection column compares the selection stroke to selection fill, not all widget text or every screen pixel. The target is 4.5:1 for normal text and 3:1 for important non-text cues; this is a targeted check, not a WCAG conformance claim.

| Theme | Body minimum | Muted minimum | Focus minimum | Selection before | Selection after |
| --- | ---: | ---: | ---: | ---: | ---: |
| Melt | 11.17 | 5.20 | 13.94 | 2.66 | 7.18 |
| Dark | 10.45 | 4.86 | 13.59 | 4.80 | 9.71 |
| Light | 11.40 | 5.52 | 11.40 | 5.25 | 10.82 |
| OLED | 15.55 | 8.54 | 17.72 | 5.85 | 11.02 |
| HighContrast | 16.29 | 12.34 | 16.29 | 7.05 | 11.02 |

### Color vision diversity (#684 partial)

Source-level simulation of full-severity protanopia, deuteranopia and tritanopia on Melt port palette using the Machado et al. 2009 linear-RGB matrices, then sRGB encoding and clipping. Euclidean 8-bit RGB distance is used only to identify potentially similar swatches, **not** as a perceptual pass/fail threshold. Nearest pairs:

| Simulation | Closest representative distinct type pair | Simulated sRGB values | RGB distance | White stroke on selected Melt fill |
| --- | --- | --- | ---: | ---: |
| Protanopia | Cage / Geometry | (142,175,245) / (130,169,250) | 14.32 | 6.78 |
| Deuteranopia | Solid / Cage | (149,173,231) / (151,177,240) | 10.05 | 7.49 |
| Tritanopia | Cage / Geometry | (194,171,190) / (183,167,187) | 12.08 | 7.15 |

The toolbar now has two non-hue cues (underline for toggled, outline for focus) in every theme. Existing port shape/tooltip mechanisms are preserved. Similar port types and actual wire appearance across themes still need visual testing; this PR does not change wire algorithms or claim #684 complete. Reference: Machado, Oliveira and Fernandes, *A Physiologically-based Model for Simulation of Color Vision Deficiency* (2009), DOI 10.1109/TVCG.2009.113.

## Automated regression commands (authored, not executed here)

```text
cargo fmt --all -- --check
cargo test --locked --bin NODES topbar_controls_fit_at_native_dpi_and_window_sizes
cargo test --locked --bin NODES compact_library_toggle_switches_visible_panel_without_resize_mutation
cargo test --locked --bin NODES library_japanese_labels_wrap_in_narrow_panel_at_each_dpi
cargo test --locked --bin NODES toolbar_selected_marker_and_focus_are_present_in_all_themes
cargo test --locked --bin NODES toolbar_focus_and_body_text_have_contrast_in_every_theme
cargo test --locked --bin NODES bundled_font_covers_representative_japanese_ui_at_fractional_dpi
cargo test --locked --bin NODES getting_started::tests
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
```

Existing Melt Tab/Enter tests are preserved. New toolbar test covers painted focus and selection markers in each theme. Widget names are supplied to egui, but OS screen-reader integration is not validated. Existing shortcut routing work (#1013) remains separate.

## Native Windows verification / comparison capture protocol

1. Build the base SHA and candidate SHA separately with `cargo build --release --locked --bin NODES`; store executable and SHA separately. Use a test project (not production user data).
2. On Windows 11 set 100%, 125%, 150%, 175%, 200% in Display settings. At each scale test 1366×768 class laptop, 1920×1080 and 3840×2160 clients where available. Record actual client pixels, native DPI, app zoom and monitor model rather than assuming requested display resolution equals client size.
3. Start each build using `NODES.exe --screenshot <new-path.png> --compact-window` for a comparable default-zoom capture. For non-default zoom, mixed-DPI monitor movement and popup/IME screenshots, use a normal launch and OS screenshot tool; screenshot mode intentionally uses app zoom 1.0. Never overwrite user files.
4. Resize smaller/larger, then move the same window between differently scaled displays without restarting. Exercise File, Edit, View, Help, all ten toolbar buttons, library/3D switches, inspector scroll, palette, project name and status. Compare focus and clipping at 0.85, 1.0, 1.35 user zoom. Verify Tab/Shift+Tab/Enter, focus return, Japanese IME and mixed-width labels.
5. Check five themes in standard display and color-vision simulation, including wire/port tooltips; record any clipped, missing or ambiguous glyphs. Capture before/after PNG pairs with the same settings, actual client size, DPI, theme, SHA, test case and outcome. Keep failures as evidence rather than editing the screenshot. Use existing visual-evidence tooling from #807 where integrated.
6. Attach real images and results to PR #1014. No screenshot or Windows result was obtained in this environment; no native verification is marked as passed.

## Current verification

- Source/related PR review and independent token/CVD calculation: completed.
- Rust toolchain, rustfmt, Cargo and direct git clone: unavailable in this environment (GitHub DNS failure).
- GUI runtime, 15-case egui regression, Windows mixed-DPI, IME, actual screenshots, screen reader and performance: not executed here.
- Required next gate: exact-head Check workflow, then native Windows evidence. Do not merge based on this document or previous SHA results alone.
