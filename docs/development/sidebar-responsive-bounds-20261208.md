# Sidebar width and responsive bounds (Draft work log)

- Baseline `main`: `54b8034b38e25038460ccc14e0ae30952ddf6565`
- Mission: improve the native egui library/workspace sidebars' drag resizing and min/max behavior on narrow screens, resizing, HiDPI, and hide/show restoration.
- Owner: this Draft branch. Scope: `src/app.rs`, `src/app/sidebar_width.rs`, `tests/fixtures/sidebar_screen_sizes.json`, `.github/workflows/sidebar-width-fixtures.yml`, and this work log.
- Exclusions: dock architecture, project persistence / `.morph`, node canvas coordinate transforms, other PR branches, and `main`.
- Initial open PR audit (2026-12-08 JST): fetched all eight pages of open pull requests; no directly sidebar-width-themed overlap found. Canvas layout and Windows root-window DPI work remain separate.
- Verification pending; do not mark CI green until exact HEAD run completes. Do not merge.
