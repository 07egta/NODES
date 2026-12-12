# Evaluate Surface (#1046, #405) — adapter audit

Public [GH1 Evaluate Surface](https://grasshopperdocs.com/components/grasshoppersurface/evaluateSurface.html): S (Surface), uv (Point); P (Point), N/U/V (Vector), F (Plane), in that order. [RhinoCommon Surface.Evaluate](https://developer.rhino3d.com/api/rhinocommon/rhino.geometry.surface/evaluate) documents derivative order Su, Sv; [SurfaceFrame](https://developer.rhino3d.com/api/rhinoscript/surface_and_polysurface_methods/surfaceframe.htm) describes the local plane. These do not establish the exact GH1 direction scaling, singularity or range policy.

| GH output | Grouped NODES port | Limit |
|---|---|---|
| P | 4 Point | Position |
| N | 5 Point | Unit normal, represented by point tuple |
| U | 6 Point | Raw normalized-UV derivative, not certified GH direction scaling |
| V | 7 Point | Raw normalized-UV derivative, not certified GH direction scaling |
| F | none | Native Plane missing; proposed ID 8, not a registered port |

IDs 0–3 and the legacy scalar routes remain unchanged. Sample::normal rejects a sphere pole (zero U derivative), but Surface::normal has an analytic normal there. Delegate to the existing API on sample-normal failure only; regular samples still evaluate once. The fallback may evaluate twice. Nonanalytic singularities remain atomic errors. A zero derivative is not a valid unit direction or frame; no fake Plane output or independent port-error claims.

Five independent analytic fixtures cover skew/reversed plane, schema, endpoints, cylinder/torus seams, sphere equator and both poles at multiple longitudes, nonfinite/out-of-range UV, generic bilinear singularity, sparse and empty branches. Expectations are explicit analytic numbers, not another node's output.

NODES still accepts two normalized scalar inputs in [0,1], rejects out-of-range UV even for periodic surfaces, and does not yet implement the GH native UV Point input/domain. #1020 owns native UV mode; #1001 owns the frame selector; #1217 owns near-pole/seam kernel precision; #1117/#1130 own production graph/evaluator. No changes to kernels, performance, evaluator, graph, UI or codec. Distinct Vector/Plane types, true Frame, unit direction behavior, per-port errors and real GH oracle remain pending. This is a focused stacked contribution to #1119; do not close #1046 or #405.

Local Rust toolchain unavailable; CI required. Tests authored, not claimed executed.
