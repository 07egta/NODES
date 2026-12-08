# Context-menu viewport placement (Draft)

Base main: `54b8034b38e25038460ccc14e0ae30952ddf6565`.

Scope: improve **placement only** in existing egui 0.33.3 context menus: screen corners, submenu flips, Japanese label width, secondary monitors and DPI scales. Preserve all menu actions, port disconnection, graph/data, serialization, keyboard and layout platforms. No new dependency or menu framework.

The UI uses egui `Popup::context_menu` plus the existing `RectAlign` algorithm and `Area` screen constraints. This PR will add a bounded placement fixture and the smallest menu-presentation-only changes needed; target SHA and CI evidence will be recorded. Related #1444, #1577 and #1606 own endpoint and wire command behavior; do not overlap their implementations. No merge to main.

Current status: branch created, fixture and code underway; no test pass claimed.

```nodes-coordination
{
  "version": 1,
  "mission": "Canvas context menu usability",
  "task": "context-menu-viewport-positioning-fixtures",
  "base_sha": "54b8034b38e25038460ccc14e0ae30952ddf6565",
  "priority": "P2",
  "state": "active",
  "issues": [],
  "depends_on": [],
  "scope": ["src/canvas.rs", "src/canvas_menu_placement.rs", "docs/development/tasks/context-menu-placement-dec08.md"],
  "checked_at": "2026-12-08T10:50:00Z",
  "verified_sha": null,
  "handoff": "Implement pure position fixture using egui RectAlign, run exact-head Check on PR; verify Windows multi-monitor and DPI manually. No main merge."
}
```
