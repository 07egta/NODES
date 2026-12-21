# Viewport input audit (#670, #671, #673, #675, #682)

Base: `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd`. This is an independent incremental patch, not a replacement for other viewport PRs.

| Issue | Main/parallel PR status | This patch |
| --- | --- | --- |
| #670 | Main has four direction buttons. #697 and #925 propose a view cube; #1017 adds three opposite directions. | No duplicate cube or direction commands. Real screenshots remain pending. |
| #671 | #922 implements 15/90/5 degree keyboard steps and focus/repeat handling; not merged at audit. | No duplicate keyboard handler. |
| #673 | Main already has Alt+empty-drag, left-to-right containment, right-to-left crossing, count, theme colors, Shift/Ctrl combine, cancellation tests. #1018 extends selection modes. | Cancel an active rectangle on a multi-touch gesture and suppress its synthetic release. Ordinary plain-drag orbit remains unchanged. |
| #675 | Main already has delayed point/curve/face hover labels, shared setting and stationary probe tests; #1018 extends the selection UI. | Hide hover labels during multi-touch and focus loss. No replacement of picking or snap. |
| #682 | Main viewport has trackpad preset scroll and pinch; horizontal-only scroll cannot reach the pan branch when wheel_zoom returns None. Canvas also reads scroll and zoom_delta. Native touch/pen is not explicitly routed in viewport. | Capture a native two-contact gesture, reuse existing zoom/pan methods, block competing emulated pointer and wheel operations, support horizontal-only trackpad pan. |

Also inspected #959 (positive submillimeter full-fit floor) and #1017 (camera limits/selected framing). Both were open, so this patch does not reimplement or change camera scale bounds or renderer. Extreme model/precision coverage relies on integration and native validation of those PRs.

## Input semantics

- Both gesture origin and initial center must be in the viewport, and egui must route the pointer to it. A gesture started in another pane is not adopted. The first sample establishes ownership; later samples are incremental, in egui logical points. Two fingers translate the previous focal-plane center and pinch about it. No independent rotation gesture.
- Focus loss (including coalesced loss/regain), viewport resize, a third finger or active cage editing cancels the gesture; it cannot resume until contacts and emulated primary button are released. While blocked, there are no synthetic click, orbit, wheel or rectangle selection actions. A pre-existing cage drag receives its end event rather than a new drag delta. Single-contact and ordinary mouse paths are unchanged; an edit already performed before a second touch is not retroactively undone.
- Invalid/non-finite positions, jumps over twice the viewport extent, and factors outside 0.125–8 per input are ignored. Repeat UI passes for the same time do not repeat the movement.
- egui 0.33.3 Touch events carry device ID, contact ID, phase, position and optional force, not a distinct pen-tip/barrel-button/eraser type. This patch does not infer pen type from pressure, nor claim native stylus button or eraser support. Existing button paths remain unchanged. The OS/backend may emit only mouse-like input, in which case native two-contact navigation is unavailable.
- Trackpad fallback remains the existing preset and zoom_delta; only horizontal-only unmodified scroll is newly routed to pan. Canvas touch editing/undo, pen mapping, and OS-specific native gesture behavior are not changed.

## Validation

Rust unit tests for the capture policy and a headless egui RawInput viewport test are included. Native Windows touch hardware, pen, high DPI, and UI profiler timings were not available; no real-device screenshots or recording. Rust toolchain and direct git clone were unavailable in the authoring environment. CI must compile and execute the tests before merge.

Windows manual regression checklist:
- On a touchscreen, pinch and translate with two fingers in both projection modes, lift one finger, move/release the other; selection, orbit and cage geometry must not change during capture.
- Begin a gesture outside the preview, cross its boundary; no camera movement. Add a third finger, change focus, resize and return; no jump, new gesture after release works.
- Test touch on canvas: accidental node drag and Undo behavior; note any failure separately. Check pen tip, barrel button and eraser independently; report actual input emitted instead of inferring support.
- Test horizontal/vertical trackpad scroll, native pinch, Ctrl+wheel, ordinary mouse click/orbit, Alt box selection, hover labels at 100/150/200% DPI. Use existing #959 and #1017 scenarios for tiny/huge geometry when integrated. Record screenshots/recording, actual device/driver and UI profiler output.

References: [#922](https://github.com/07egta/NODES/pull/922), [#959](https://github.com/07egta/NODES/pull/959), [#1017](https://github.com/07egta/NODES/pull/1017), [#1018](https://github.com/07egta/NODES/pull/1018), [#925](https://github.com/07egta/NODES/pull/925), [#697](https://github.com/07egta/NODES/pull/697), [egui 0.33.3 touch state](https://docs.rs/egui/0.33.3/src/egui/input_state/touch_state.rs.html).
