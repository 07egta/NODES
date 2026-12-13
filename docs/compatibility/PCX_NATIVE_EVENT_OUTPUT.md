# PCX native event output adapter

Base: `54b8034b38e25038460ccc14e0ae30952ddf6565`. Scope: conversion of already-resolved Curve | Plane
events, not geometry intersection or graph integration.

## Contract

[Grasshopper PCX public component documentation](https://grasshopperdocs.com/components/grasshopperintersect/curvePlane.html)
lists three outputs, in order: P (Point), t (Number), uv (Point).
[RhinoCommon IntersectionEvent](https://developer.rhino3d.com/api/rhinocommon/type/rhino.geometry.intersect.intersectionevent/)
distinguishes point events from overlap intervals. The
[RhinoScript plane/curve event contract](https://developer.rhino3d.com/api/rhinoscript/line_and_plane_methods/planecurveintersection.htm)
also distinguishes curve parameters and plane U/V coordinates, including overlap
endpoints. These APIs do not establish how Grasshopper flattens overlap events.

The adapter accepts ordered native-domain point events and an existing
orthonormal plane frame. It emits aligned typed P, t and uv lists in that order,
preserving event identity, even for repeated world positions. It does not infer
parameters from nearest points, normalize the native domain, or change the Plane
type. A no-hit report produces three empty lists. An overlap report is an explicit
error, not a fabricated intersection or a silent empty success; this is a
conservative NODES policy pending an actual GH runtime capture, not verified GH
overlap behavior.

## Analytic adapter fixtures

`cargo test --locked --lib gh_curve_surface::pcx_output::tests` exercises the
actual new converter using hand-derived events: two ordered crossings, translated
rotated plane, oblique UV basis and negative parameter, quadratic tangency,
repeated point with distinct parameters, no hit, whole/partial coplanar overlap,
invalid frame and nonfinite event. The oblique UV tolerance is 1e-12; other
expected values are exactly representable. These are converter fixtures, not
tests of root finding or a Grasshopper executable.

## Integration boundary

Main's `CurvePlaneIntersect` receives an axis plus position and converts
`plane_hits` (point, sampled segment index) to points only. That information
cannot recover all native parameters or overlapping intervals, and there is no
native Plane input. Generic X/Y/Z ports are not t/uv. No existing node behavior,
port registry, evaluator, Plane type, Curve Curve node or intersection engine
is modified. This new module is available for later wiring, not an end-to-end
PCX implementation.

Related open PRs: #535 (sampled contacts), #843 (native piece-local plane report),
#950 (normalized companion nodes), #1239 (combined contract audit). This change
does not repeat those solvers, companions or point-only fixtures. Future wiring
needs native parameter provenance (including oriented piece-to-domain mapping),
a shared multi-output event payload, and GH runtime overlap/order evidence.
Do not treat piece-local t or independently reconstructed closest parameters as
native curve t.

## Verification

Local Rust/Cargo/rustfmt unavailable and direct GitHub DNS fails. Existing Check
workflow covers formatting, Clippy, Linux/Windows all-target testing and builds.
Only CI for this PR's exact head SHA can establish compilation/test status.
Draft; do not merge.
