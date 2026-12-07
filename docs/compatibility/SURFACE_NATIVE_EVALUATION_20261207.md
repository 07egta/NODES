# Native UV point evaluation and analytic surface node oracles

Refs #405. This increment is independent of #1001 (closest UV, frame, domain bounds,
principal ordering, isocurves), #886 (grid frames and direction validation),
and #989 (editing). It changes only the existing Evaluate Surface point adapter
and adds independent tests, with no new node IDs, kernel, display, import,
persistence, surface generation or editing changes.

## Contract

* `EvaluateSurface`: the optional trailing `uv_mode` is 0 by default, retaining
  normalized U/V in [0,1], including old saved graphs and direct three-argument calls.
* Mode 1 accepts the original native knot interval on supported nonperiodic NURBS.
  Exact endpoints map to 0 and 1. The input bounds cover the current kernel's
  legal native knots (±1e9); actual interval membership is checked at evaluation.
* Native analytic primitives (plane, sphere, cylinder/frustum, torus) use
  NODES' normalized chart in both modes, not Rhino's native angle or length units.
* Mode 1 uses the existing exact-form API, which copies bounded control arrays and
  rejects closed-U NURBS. No mesh sampling and no kernel edits. Multispan native
  parameters must round-trip to the identical binary64 native value through the
  current normalized evaluator; if this fails, reject instead of silently
  evaluating a different knot cell. This conservative policy can reject some
  ordinary fractional native inputs; it is not unrestricted native evaluation.
  Full linear/quadratic Bernstein spans use the normalized ratio directly.
* The legacy point output is unchanged. Separate normal, derivative and curvature
  nodes still accept normalized U/V. Trimmed B-rep face boundaries, face orientation,
  Plane output, simultaneous GH ports and Data Tree conformance remain outside
  this increment.

## Independent oracles

`cargo test --locked --test surface_native_evaluation_oracles` exercises
piecewise nonunit native knot charts, endpoints, old calls and graph defaults,
out-of-range/nonfinite/precision-loss inputs, and analytic plane, cylinder,
sphere and torus points, outward normals, signed principal, mean, Gaussian and
Euler directional curvature at 3 model scales and seam/pole samples.
The oracle uses dimensionless closed-form curvature values; it never compares
the implementation to itself as the only accuracy check. The current sphere-pole
policy distinguishes valid position and analytic normal from undefined UV frame/
curvature. These are authored mathematical assertions, not executed results or
measurements from Rhino.

## Public reference

- GH1 Evaluate Surface: https://grasshopperdocs.com/components/grasshoppersurface/evaluateSurface.html
- GH1 Surface Curvature: https://grasshopperdocs.com/components/grasshoppersurface/surfaceCurvature.html
- GH1 Principal Curvature: https://grasshopperdocs.com/components/grasshoppersurface/principalCurvature.html
- GH1 Surface Closest Point: https://grasshopperdocs.com/components/grasshoppersurface/surfaceClosestPoint.html
- GH1 Surface Frames: https://grasshopperdocs.com/components/grasshoppersurface/surfaceFrames.html
- RhinoCommon Surface: https://developer.rhino3d.com/api/rhinocommon/type/rhino.geometry.surface/

GH Evaluate Surface accepts a UV point and produces location, normal, U/V
directions and a frame. NODES still has separate scalar U/V inputs and one
point output here. Signed principal order in the existing NODES nodes is retained;
GH's absolute-magnitude ordering is addressed by #1001, not this change.
Rhino/GH runtime comparisons, Rust formatting, compilation and tests not run
in the authoring environment. Keep draft until checked on exact head.
