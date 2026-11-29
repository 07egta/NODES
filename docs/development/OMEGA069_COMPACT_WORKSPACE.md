# Ω069 — compact workspace and UI scale

開始: 2026-11-29 JST / base `ab17547975373da0faecff34fb2eb3cfb9d5b12a`.

## Scope and coordination
- Read AGENTS.md, CONTRIBUTING.md, Cargo.toml, NODE_COVERAGE.md, ROADMAP.md, STATUS.md and current app/theme/help/settings implementation on main. Existing 12 workspace modes, per-mode visibility settings and three themes are retained.
- Open PR search (workspace / panel / DPI / accessibility / Ω069) and open PR list inspected. #211 changes wording and theme tokens; #183 concerns file picker. Avoid their text/theme work and graph/canvas/geometry contracts. Only compact panel availability and UI zoom preference in this unit.
- Current source hides the requested library whenever the 3D panel is enabled and available width is below 850 egui points, even though the visibility checkbox remains selected. Help offers 0.85–1.35 UI zoom, but the application field is initialized to 1 and does not load/save that preference.
- Plan: eliminate the unnecessary suppression within feasible panel widths, keep visibility controls truthful, preserve a canvas width budget, and make existing UI scaling discoverable in View, restore a bounded valid preference, and add regression tests in existing source test module. Do not change native graph schema, node IDs, geometry, dependencies or icons.

## Public references (behavior only)
- Rhino 8: https://docs.mcneel.com/rhino/8/help/en-us/user_interface/container_options.htm — adjustable panels and visible control names.
- Rhino 8: https://docs.mcneel.com/rhino/8/help/en-us/options/appearance.htm — display preferences separate from document.
- Rhino 9: https://www.rhino3d.com/9/new/ and https://www.rhino3d.com/features/user-interface/command-line/ — portable workspace and unified interface are design direction, not proof of parity.
- egui 0.33.3: https://docs.rs/egui/0.33.3/egui/struct.Context.html#method.set_zoom_factor — app zoom multiplied by monitor scale; changes take effect next pass. Never persist monitor pixel density as app zoom.
- WCAG 2.2: https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum and https://www.w3.org/WAI/standards-guidelines/wcag/new-in-22/ — use contrast/focus visibility as test guidance only, not a desktop conformance claim.

## Verification plan
Run current CONTRIBUTING.md gates on exact head via Linux/Windows CI. Native Windows: 1366x768 at 100/125/150% OS scale, 1920x1080, dual monitors; set zoom 85/100/115/135%, switch workspace and restart, verify Japanese labels and text/keyboard navigation, panel visibility and resizing, screenshot. Preserve real screenshots and first-use task timings (not yet measured).
Local environment has no cargo/rustfmt on PATH; GitHub HTTPS git access failed DNS. Use authorized GitHub connector and leave draft pending CI/native verification. No direct main push/force/merge.
