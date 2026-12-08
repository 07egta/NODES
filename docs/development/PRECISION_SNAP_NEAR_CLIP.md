# Precision snap near-clip follow-up (2026-12-08)

Refs #1066, #676, #678, #681 (partial, no closure).

## Ownership and scope

Stacked exclusively on #1171 at `9d6fd5822d7ab83362186811c138ecb47d24f68d`. Audited main
`29305e2b9b9015ac1143966cab004438eed03623` (parent candidate 53 ahead / 49 behind).
#933 owns object snapping, #1094 coordinate entry, #1132 canvas and read-only
measurement, #924/#969 dimension guides, #891 bounded canvas layout. #1423
at `60ce1702a37f283aa15b7191e493e078451b3d86` owns measurement label
layout on the same parent. This follow-up changes neither measurement label,
canvas, kernel, renderer, selection nor project codec. Reconcile the parent
first, then recheck both siblings against the actual integration head.

## Analytic defects and fixtures

- A segment with one vertex beyond the projection's near limit previously
  discarded the entire segment during nearest-point and intersection lookup.
  Clip only the visible portion for inverse projection; original topology
  remains authoritative. For eye distance 10 mm, segment (-2,0,0) to (2,0,10)
  and cursor projected from (-1,0,2.5), the exact result is (-1,0,2.5).
  A vertical segment through that point intersects there. Reversed endpoint
  order and entirely clipped geometry are tested.
- A face with one vertex beyond the near limit previously contributed no
  occlusion. With eye distance 10, triangle (-2,-2,2), (2,-2,2), (0,2,10)
  intersects the central viewing ray at (0,0,6). A mesh vertex at (0,0,0)
  must not win. Test both winding directions and a preview-only face.
  Synthetic clipping edges are not exposed as topological features.
- Equivalent screen scale at 0.001, 1, 25.4 and 1000 model mm: exact crossing
  and near point remain invariant after converting back; projected crossings
  at different depths are not 3D intersections. NODES uses model millimetres;
  these are explicitly converted numeric fixtures, not a new document unit
  system or proof of automatic suffix conversion.
- At eye distance 100, CPlane XY at z=94 is valid, z=95 (w=0.05) and z=96
  are invalid in perspective. The raw probe and ranked grid candidates use
  the same strict cutoff. Ctrl suppresses lattice candidates without changing
  settings. Uses the existing plane and grid APIs.

## Exact head CI and limitations

The new focused workflow checks out the exact PR head, verifies its SHA,
runs the actual object-snap source and all its unit tests with native rustc
on Windows and Linux, and separately runs the locked CPlane and viewport
tests on Windows. The normal full Check remains mandatory; no result is
inferred from a parent or a different SHA.

Parent Check 47846190667 failed at rustfmt (Linux); Windows skipped.
No local Rust/Cargo or physical Windows desktop was available to this author.
Source inspection and authored tests are not a test pass. The clamped renderer
region remains intentionally non-invertible; the near-boundary margin is
conservative. No full-screen projection clipping or general NURBS exactness
claim. No area/volume, multi-view, group snap, command integration, or new unit
system is delivered here.

## Windows physical acceptance procedure (not executed)

1. Load known box (3 x 4 x 12 mm), opt in to the three individual dimension
   guides. Expect axis lengths 3, 4, 12 and opposite-corner distance 13 mm.
   Confirm volume/weight unknown status unchanged, and save before/after
   read-only measurement: no measurement in the saved project.
2. Switch orthographic/perspective and XY/XZ/YZ; then translate/rotate a
   named CPlane. Compare the same local input and grid point in world XYZ.
   Confirm Ctrl during release temporarily bypasses snapping and restores it
   on release; repeat for node/reroute canvas placement using the parent tests.
3. Bring a long edge and a partially visible face across the eye cutoff.
   On the valid visible side select a near point and a real intersection.
   A background mesh vertex covered by the visible face must not win.
   Repeat with the camera rotated, and at Windows DPI 100/150/200%.
4. Repeat scaled fixtures with inch-to-mm and metre-to-mm values entered as
   numeric mm. Confirm unchanged logical aperture and actual distances in mm,
   no false intersection at different depth, no synthetic endpoint.
5. Take actual screenshots of dimension lines, exact/approximate state,
   and distance/angle readouts, and record click-to-result p50/p95 for
   1k/10k/100k primitives using the same viewport, hardware and candidate
   settings. No latency or screenshot evidence exists yet.

Keep Draft and all four Issues open until actual integration CI and
physical acceptance are complete.
