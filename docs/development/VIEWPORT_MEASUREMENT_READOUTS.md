# 3D point measurement readouts

Refs #1066 / #681, follow-up to #1171 (not a second measurement engine).
Pinned base: `9d6fd5822d7ab83362186811c138ecb47d24f68d`; audited main `29305e2b9b9015ac1143966cab004438eed03623`. This branch is intentionally stacked on the integration candidate, which is diverged from main. Do not merge or close issues on this evidence alone.

## Display contract

- Preserve the computed world-space value, mm/degree units, approximation flag and detailed numeric readout.
- Compact values carry a Japanese kind name, up to three decimal places, at least one decimal place; scientific notation outside [0.001, 1e9) for nonzero values.
- A distance or radius label follows the projected segment midpoint with a perpendicular offset. An angle label is offset from the projected vertex using the projected ray bisector; no angle is computed from the projection.
- Candidate label rectangles stay in the viewport, away from the endpoint markers, status/help bands and existing orientation triad. If no placement fits, show a clearly detached result; for very small viewports retain the detailed control-panel readout. No global collision solver for the other overlays is claimed.
- Solid contrasting label backing, same existing line/circle painting and original world geometry. Off-screen/unbounded projections never feed guide lines to the painter.

## Regression and native check

```sh
cargo test --locked --bin NODES viewport::precision_measure::tests:: -- --nocapture
```

Independent fixtures: 3-4-12 diagonal = 13 mm; perpendicular rays = 90 degrees; translated center/rim 3-4-5 = 5 mm; tiny/zero/approximate values; exact screen midpoint and offset, translation, angle vertex, opposite rays, end-on projection, viewport edge, detached label and insufficient space. Headless egui output checks real text positions for local and detached distance results.

Windows manual checklist (not executed in the authoring environment): on the stacked candidate enter the above world coordinates, switch light/dark, pan/zoom/rotate with both projection modes, reduce viewport dimensions, move the shape out of view, enable box-size guides, and verify the labels remain readable and the detailed values unchanged. Check approximate-candidate wording and native 100/150/200% DPI. No physical Windows validation or global overlay collision acceptance is claimed. The dedicated workflow checks the exact PR head, independently of upstream formatting failures; the normal Check remains required.
