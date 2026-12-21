# Curve Extremes: GH1 contract and NODES boundary

## Public references

- GH1 Curve > Analysis > Extremes: https://grasshopperdocs.com/components/grasshoppercurve/extremes.html
  - Inputs: Curve C; Plane P.
  - Outputs: Highest H (Point); Lowest L (Point).
  - Height is measured along the supplied plane's normal (not world Z).
- GH2 catalog: https://www.rhino3d.com/docs/grasshopper2/specs/
  - Curve Extremes is listed, but a corresponding exact matching output contract was not independently verified.
- This is distinct from Maths > Util > Extremes of generic list values.

## NODES implementation and non-equivalences

Baseline main: `54b8034b38e25038460ccc14e0ae30952ddf6565`.

No Curve Extremes NodeKind existed on that baseline. The new CurveExtremes is
an independent, deliberately restricted adapter over existing CurveGeometry.
No bounding box, general curve analyzer, or curve geometry engine is modified.

NODES currently stores a single primary output tree per node; it does **not**
yet publish both H and L typed output ports. This implementation therefore
uses `mode=0` for Highest point, `mode=1` for Lowest point. `mode=2`
and `mode=3` are **NODES-only** normalized parameter outputs for the chosen
highest/lowest point; GH1 does not document parameter outputs. These are
selection modes, not four GH1 output ports.

NODES' Plane value is represented here by two point-typed inputs: origin and
normal; the origin does not change extrema for a fixed normal. Normal is
normalized; a zero vector is rejected. A constant projection or tied extreme
deterministically chooses the earliest **normalized** curve parameter. In a
completely flat segment this means the start of that plateau. These tie
rules are NODES decisions rather than an asserted GH1 tie contract.

## Exact supported subset

- Piecewise-linear curves (including polyline knot discontinuities).
- Non-rational, degree-2 NURBS and reversed/subinterval geometry.
- Each distinct knot boundary plus one interior derivative zero per quadratic
  span are evaluated using existing exact point and derivative methods.
- Candidate height comparison uses a 1e-12 scaled guard for stable ties.
- No preview-point search, bounding-box approximation or synthetic extrema.

Unsupported cases are explicit errors rather than guessed points:
- Rational NURBS including exact circles (even if the preview is a polyline).
- Cubic and higher-order curves.
- Non-NURBS analytic curves such as helix.
- Invalid direction vectors, non-finite geometry, zero-length domain.

The internal exact-search contract does **not** establish full GH1 output-port
compatibility, nor do the tests establish Rhino runtime parity. A future port-
aware adapter can expose H and L simultaneously without changing the geometry
search logic. Coverage is in `tests/curve_extremes_gh_fixture.rs`.

## Local and CI validation

GitHub Actions for the exact PR HEAD must be checked before integration.
The linked development environment had no installed Rust toolchain, so no
local Rust test, Clippy, or rustfmt pass is asserted in this change log.
