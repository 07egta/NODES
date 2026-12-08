# Canvas cursor-anchored zoom: regression audit

Base: `54b8034b38e25038460ccc14e0ae30952ddf6565`. Independent of #1214 (test-only HiDPI audit), #1587 (port/dialog DPI), #1194 (card virtualization), #1212 (gesture cancellation), #1610 (wire anchors), and #1017 (3D camera). Shared canvas.rs needs integration review; no dependencies on their branches.

## Contract

- Logical screen point S = rect.min + pan + world * zoom. For unchanged anchor A = S - rect.min, pan' = pan + (pan - A) * (zoom'/zoom - 1). Use f64 for this calculation, with the actual clamped and rounded f32 zoom, then store f32 as before.
- Ordinary wheel/keyboard gain 0.002, wheel step cap +/-500, graph zoom 0.1..2.5, existing pan envelope +/-1e7, and center anchor for keyboard are retained. No movement when the represented zoom is unchanged; invalid factor/anchor/current transform does not mutate it. Saved project format is unchanged.
- Native egui factor is used directly for Trackpad pinch and Ctrl/Cmd-scroll, falling back to the ordinary wheel factor when no eligible factor is reported. Avoid applying both. This intentionally uses egui's native modified-wheel sensitivity rather than the ordinary wheel gain; Standard/Mouse unmodified pinch behavior stays unchanged. Plain Trackpad scroll still pans; middle/Space pan, minimap, focus gates and 3D viewport remain untouched.
- When the pan envelope is reached, exact anchoring may be impossible; preserve existing clamp. Very large coordinates are still limited by the existing f32 storage/render precision. No subpixel guarantee outside the tested coordinate envelope.

## Fixtures

`src/canvas_cursor_zoom_tests.rs`: independent coordinate oracle with offset origin; 100 round trips at four edges and center across five scale values; exact bitwise no-op at both zoom limits and a sub-representable step; saturation and reversal; invalid factor/scroll/anchor and existing pan envelope; routing for all presets; real egui RawInput Zoom events across DPI 100/125/150/200/100%, and modified MouseWheel delivery. The input-level egui test uses the same factor selection and transform as the canvas, not a native OS gesture or full GraphCanvas render. Error bound for ordinary fixture anchors: 0.25 physical pixels per roundtrip check.

Known exact oracle: rect.min=(40,20), cursor=(340,220), initial pan=(60,-40), zoom=1.2, world=(200,200); factor 1.5 gives pan=(-60,-160), zoom=1.8; factor 2/3 restores original within rounding tolerance.

## Verification

Existing Check workflow runs cargo fmt, check, strict Clippy and all-target tests, and Windows tests after Linux. Run `cargo test --locked --bin NODES cursor_zoom_` for the focused fixtures. Local Rust/cargo/rustfmt unavailable and direct Git DNS failed; no Rust execution or native Windows success claimed before exact-head CI. Use the PR-associated head SHA and separately identify the actual checkout SHA for pull_request runs.

Manual Windows follow-up (not executed): test mouse wheel at each canvas corner and center, repeated zoom in/out, hold wheel outward at both limits then reverse, Trackpad plain pan/modified scroll/pinch (including slow sub-steps), outside canvas/minimap/focused text field, mixed-DPI monitors 100/125/150/200% with app UI scale 100/125% and return to original monitor. Record OS/device, effective scale, commit, pointer/marker coordinates in client physical pixels, and video/screenshots. Ordinary visible marker target <1 physical pixel excluding pan-envelope/large-f32 limitations; check that graph positions and selection are unchanged. Do not infer native input fidelity from synthetic RawInput.
