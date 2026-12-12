# Local tensor surface matching

`solidcraft_kernel::match_tensor_surface` is an opt-in, control-net-preserving alternative to the existing bridge-based `match_surface`. It edits only the first 1–4 control rows of a fully clamped untrimmed tensor patch. The target, source knots/degrees, remaining control points and selected opposite-boundary jets are preserved. No shared evaluator, fillet, blend generation or surface analysis node is modified.

Reference: [Rhino 9 MatchSrf](https://docs.mcneel.com/rhino/9/help/en-us/commands/matchsrf.htm), which exposes positional, tangent and curvature matching and opposite-boundary preservation. This implementation is narrower: it requires compatible full isoparametric edges, identical normalized along-edge knot vectors (possibly reversed), adequate editable rows and positive rational weights. It does not implement trimmed targets, automatic closest-point correspondence, knot refinement, multiple-edge matching, or averaging.

The solver equates homogeneous boundary jets under a constant affine transverse parameter scale with opposite inward directions. This sufficient Ck construction implies Gk on regular charts, but is not a complete general Gk optimizer. G3 uses the same jet construction, with coefficient residual validation and independent G0–G2 samples; independent geometric third-order analysis is not provided. Internal along-edge knots must have sufficient guaranteed differentiability for the requested order.

Options include explicit edges, reversed along-edge correspondence, requested and opposite-edge continuity, cross scale, row limit, model-unit control/whole-surface displacement limits, distance/angle and absolute normal-curvature tensor tolerances. A failed constraint returns an error without changing either input. Rational shape displacement has a conservative control-hull bound; the report also includes same-parameter grid RMS and max displacement, sampled seam residuals and coefficient-jet residual. Sampled angle/curvature are not global certificates, nor is the solver a global self-intersection or foldover detector.

Focused tests:
```sh
cargo test -p solidcraft-kernel tensor_match::tests
```

Tests cover a known parabola, nonuniform cross knots, G0–G3, unchanged far rows, rational reversed correspondence, swapped axes and explicit failure cases. The feature is exposed as a kernel API; the existing node/command and UI are not switched automatically. Local build/CI verification is required before release.
