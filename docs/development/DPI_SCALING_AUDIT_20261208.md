# Common UI DPI audit (2026-12-08)

Base: `54b8034b38e25038460ccc14e0ae30952ddf6565`. The native Rust eframe/egui stack receives OS DPI from winit. NODES separately stores user zoom `ui_scale` (0.85..=1.35) and calls `Context::set_zoom_factor`; this is **not** the Windows DPI percentage.

## Automated fixture (not hardware certification)

`src/dpi_audit_tests.rs` checks logical and physical pixel relationships at 100%, 125%, 150%, 200% with user zoom 0.85, 1.00, 1.35. It creates an egui context with real NODES theme text, a Japanese label, an ordinary button and dialog; checks drawn shapes, control bounds and that OS DPI and zoom multiply **once**. Run `cargo test --bin nodes dpi_audit_tests --locked` (bin target name should be checked against Cargo.toml), plus `cargo fmt --all -- --check` and `cargo clippy --all-targets -- -D warnings`.

This fixture is **headless**. It cannot prove native Windows font rasterization, actual taskbar placement, icon sharpness, OS scale notifications, or no pixel clipping in the entire application. Existing Windows CI is the source of automated status; do not claim pass until the workflow for the exact PR head SHA finishes.

## Manual Windows matrix — all rows pending

| Scale | Text (Japanese/English) | Icons and sharpness | Dialog and tooltip clipping | Click/drag areas | Monitor-to-monitor transitions |
| --- | --- | --- | --- | --- | --- |
| 100% | Not checked | Not checked | Not checked | Not checked | Not checked |
| 125% | Not checked | Not checked | Not checked | Not checked | Not checked |
| 150% | Not checked | Not checked | Not checked | Not checked | Not checked |
| 200% | Not checked | Not checked | Not checked | Not checked | Not checked |

At each scale, launch at 1200×720 logical points and a compact window, check Japanese node titles, labels, UI icons, help dialog, save/export dialogs, keyboard focus, selection and scrolling. Attach screenshots before claiming any visual PASS. On mixed-DPI dual monitors, move the window while open, verify native DPI changes, relaunch and verify settings persist. Keep port-specific hit-tests and context-menu positioning out of this scope. Check tiny physical screens separately: high DPI is not the same as sufficient logical window size.

## Current design decision and limits

The existing egui native DPI pipeline is preserved; there is **no custom scale multiplication**, no renderer/input router changes and no alteration of per-port hit boxes or context menu geometry. This avoids introducing double scaling. Small shared-font or spacing adjustments should only be considered after an observable failing fixture or verified Windows screenshot; none is asserted here.