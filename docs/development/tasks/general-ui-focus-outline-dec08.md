# General UI keyboard focus outline (2026-12-08)

## Scope and base
- Based on main commit `54b8034b38e25038460ccc14e0ae30952ddf6565`. Only the general egui focus overlay, the semantic focus color token, registration and RawInput fixtures are changed.
- Use `Context::memory().focused()`, `Context::read_response()`, `Response::has_focus()`, `enabled()`, `Sense::is_focusable()` and the existing modal-layer interaction guard. No parallel focus model, Tab handler or keyboard dispatch.
- Draw a 2-point theme-specific outside border **after** all normal panels and dialogs, in the focused control's own egui layer. A focused control with an offscreen/partially clipped bounds, inactive OS window, disabled state or lower-than-modal layer receives no overlay. Non-focused controls receive none.
- The app's keyboard routing, command palette, custom node port mode, geometry, theme engine and saved project model are not touched. Existing native per-widget focus decorations may remain.

## Independent fixtures
- `control_focus::tests::tab_and_shift_tab_follow_egui_focus_without_modifying_keys`: Tab and Shift+Tab retain egui focus ownership without custom event handlers.
- `control_focus::tests::disabled_or_unfocused_controls_have_no_outline`: disabled button and unfocused state do not produce an outline.
- `control_focus::tests::modal_hides_background_focus_and_close_restores_visible_control`: while modal is open, a previously focused background button is never the painted focus; after close, a focused control may be indicated again.
- `control_focus::tests::focus_outline_palette_remains_visible_in_light_and_dark`: light, dark, Melt ring colors have contrast >=3:1 against the general panel.

## CI and manual acceptance
Existing `.github/workflows/windows.yml` runs on `pull_request`: format, full Rust check, strict Clippy, unit tests, Linux and Windows builds. Match its **head SHA**; an opened run, queued run or green mergeability check does not equal successful CI.

On Windows, check Tab/Shift+Tab around main controls (buttons, text fields, checkbox, combo and slider), dialog open/close and keyboard focus return, disabled elements, focus loss/re-entry, different DPI and scrolling, as well as dark/light/Melt. Check no unintended large focus border around the custom 3D viewport or node canvas and no collision with file-picker #1323, keyboard binding #1013, command palette #1642 or port mode #1115.

The native keyboard/mouse and screen reader outcomes are **not** claimed as verified by the headless tests. No main merge is authorized. AI-generated: ChatGPT.

```nodes-coordination
{
  "version": 1,
  "mission": "general UI keyboard focus visibility",
  "task": "general-ui-focus-outline-dec08",
  "base_sha": "54b8034b38e25038460ccc14e0ae30952ddf6565",
  "priority": "P2",
  "state": "review",
  "issues": [],
  "depends_on": [],
  "scope": ["src/control_focus.rs", "src/theme.rs", "src/app.rs", "src/main.rs", "docs/development/tasks/general-ui-focus-outline-dec08.md"],
  "verified_sha": null,
  "handoff": "Check exact-head CI and Windows GUI Tab, modal, clipped scroll and canvas isolation before merging; keep draft."
}
```
