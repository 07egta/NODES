# Node canvas pen and touch audit

Base main SHA: `54b8034b38e25038460ccc14e0ae30952ddf6565`. Only node canvas input handling is changed.

## Scope and findings
egui emits Touch events alongside pointer events. Existing canvas
click/drag/menus handle ordinary single-contact pen or touch. Previously
there was no canvas-specific gate for cancelled or multi-contact releases.
The new guard allows normal tap, drag, and stationary long press through
egui; a second contact, TouchPhase::Cancel, PointerGone during contact,
or focus loss blocks synthetic pointer actions and clears canvas gesture
state until released and one clean recovery frame has passed.

This does not add pinch/zoom recognition, pen pressure, barrel button,
eraser support, or custom long-press timing. Long press can invoke a menu
only when the OS/egui backend emits a secondary click.

## Mock event fixtures
The `canvas_touch::tests` module tests mouse, tap, drag, long press,
multitouch, input cancellation, focus loss, pointer disappearance,
duplicate contact starts, and transition back to mouse.

Run `cargo test --locked --bin NODES canvas_touch::tests`.
The dedicated CI checks out and verifies the **exact PR head SHA** before
running rustfmt and the mock tests. General Windows/Linux full builds,
Clippy, and all-target checks are provided by existing repository CI.

## Real-device validation: NOT VERIFIED
- [ ] Windows pen tip tap, drag, right click and port interactions
- [ ] Touch tap, drag and OS-generated long press/context menu
- [ ] Simultaneous contacts never cause unwanted graph edits
- [ ] Cancel and device switch produce no delayed mouse click/drop
- [ ] DPI 100%, 125%, 150%, 200% on actual touchscreen hardware
- [ ] Combined physical pen + mouse and synthetic pointer ordering

Known limitation: positions changed before cancellation are not rolled
back. Simultaneous real mouse vs synthesized touch pointer is not
distinguishable with this event gate. Native device tests, visual checks,
and performance measurement were not available in this environment.
