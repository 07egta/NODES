# Output wire frame anchors — independent audit (2026-12-08)

## Scope and findings

Pinned main: `54b8034b38e25038460ccc14e0ae30952ddf6565`. Main's ordinary `GraphCanvas` paints a single primary
output per card. The XYZ operation creates three ordinary PointComponent cards;
the experimental `typed_port_editor.rs` uses a list of buttons, not a drawn
multi-output node. `multi_port::declared_outputs` provides real Point
Result/X/Y/Z and Dispatch Result/A/B descriptors, but native per-output canvas
wiring is not integrated. Do not count this patch as native multi-output GUI
completion. No connection contract, evaluator, PortId, save format, insertion,
folding, zoom/pan input or new graph model changes.

Static defects:
- The output endpoint was transformed from world coordinates independently
  of the painted rectangle. At large world coordinates with compensating pan,
  f32 rounding can place it slightly off the right edge/footer. Derive the
  output anchor from the same screen rectangle instead.
- Committed wires and cards are drawn before header-drag mutation. The pending
  wire read the live graph after mutation, so it could lead the visible marker
  by one frame. Resolve the visible source from the existing cloned card list;
  off-screen sources retain the live fallback. No new persistent cache.

The shared row geometry takes a row index counted upward from the bottom.
Future multi-output rendering must reserve sufficient card height and resolve
the row by the current PortRef/declared display order; do not reinterpret a
PortId as an array index. The ordinary path only calls row zero. Reroutes retain
their right-middle anchor. The bounded scan is only for one active preview.

## Fixtures

`src/canvas_wire_anchor_tests.rs` contains four independent Rust tests:
- Current declared Point/Dispatch IDs and explicit expected screen coordinates
  for synthetic resized multi-row cards across translation, origin, pan, zoom.
  This is a geometry fixture, not an integrated native GUI.
- Exact output/card-edge equality at a cancellation-prone large world position,
  including reroute and two different ordinary card heights.
- Actual egui painted Bézier endpoints and numeric port marker centers for the
  XYZ adapter cards after node movement, zoom, pan and viewport size changes,
  including fan-out. The camera values are injected rather than raw wheel events.
- Actual egui header drag with a pending click-to-connect wire; verifies a
  position mutation and checks that its Bézier starts at the visible marker.

Commands (not run locally: rustc/cargo/rustfmt absent and direct clone DNS
failed in this environment; GitHub connector is available):

```sh
cargo fmt --all -- --check
cargo test --locked --bin NODES wire_anchor_tests
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

Use the existing Check workflow (develop push and pull_request); record run
head SHA and actual checked-out merge SHA separately. Do not infer passing
checks from authoring tests. No Windows GUI or native multi-row GUI verified.

## Windows manual acceptance (after a passing build)

1. Add Point, extract X/Y/Z via the output menu, connect each coordinate to
   separate Add inputs; branch X to a second input. Check wire starts at the
   visible marker, not an adjacent coordinate card.
2. Click the X output to begin a wire. While it is pending, drag the source
   header, then escape. Inspect the temporary and committed anchors on each
   movement frame and after snap. Repeat for a reroute.
3. At graph zoom 75%, 100%, 125%, 200%, pan horizontally/vertically; resize
   the window and verify the same endpoints. Ordinary main has no per-card
   resize control; native multi-row card resize remains future acceptance.
4. After the native graph and canvas integration lands, repeat on one card
   with Result/X/Y/Z and Dispatch A/B, including row reorder and unconnected
   rows. Use stable PortRef identities supplied by that integration.

## Coordination

Related open work: #1115/#1510 folded cards and keyboard accessibility,
#1444 endpoint menus, #1577 midpoint insertion, #1212 gesture cancellation,
#1194 card culling, #1214/#1587 DPI interaction, #1117 native graph,
#1130 evaluation. Reviewed their metadata and available canvas hunks; this
patch is output row geometry and same-frame preview anchoring only. Shared
canvas.rs integration (especially #1115's display_output and #1212 gesture
guard) still needs manual reconciliation. No dependency for this partial
ordinary-canvas fix, no other branch edits, no main merge.
