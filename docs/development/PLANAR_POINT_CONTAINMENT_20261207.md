# Arbitrary-plane point containment (2026-12-07)

Base: `b6adb9e7688104acc1971ac87c617ca8b9fc0699`.

## Coordination

PR #930 owns the standalone integer-grid planar region API and its Boolean,
hierarchy, triangulation and plane-frame implementation. This increment owns the
existing `PointInCurve` graph node only and is independently based on main.
It does not introduce a second Boolean engine or depend on #930. #886 edits
other curve/surface operations in the shared node file; #566 edits orientation
in gh_extra.rs. #835/#830 own self-intersection algorithms; untouched.
Refs #272 and #405 (partial; do not close either).

## Semantics

- Mode 0 (default) preserves the XY projection and its former tolerance.
  Existing two-input calls and serialized port keys are unchanged.
- Mode 1 is arbitrary-plane even-odd; mode 2 is nonzero winding.
  Returns 0 outside, 1 on a traced segment, 2 inside. A query outside the
  plane-distance tolerance returns 0. The distance to the projected contour
  uses the same absolute model-unit tolerance independently.
- Plane inference uses a local origin, longest baseline and maximum transverse
  distance, with scale normalization; degeneracy and nonplanar contours are
  rejected rather than silently flattened.
- The arbitrary-plane modes are restricted to legacy closed polylines and
  continuous degree-one NURBS on their active interval. Native knot endpoints
  are evaluated instead of reading display points. A native seam larger than
  tolerance is rejected; a smaller gap is closed by a final straight edge.
  Nonlinear native curves and discontinuities are rejected, not approximated
  without consent. Boundary is the original traced contour, not the
  regularized Boolean boundary.
- Orientation uses the existing exact binary64 sign on projected coordinates.
  Plane inference, projection and distances remain floating-point, not
  certified exact real geometry. Features at or below the tolerance or poorly
  conditioned planes are not certified. No Rhino parity claim.

## Verification

Rust regression tests in `tests/planar_point_containment_dec07.rs`: legacy
mode, vertical/oblique planes, direction reversal, self-crossing, double
winding/retracing, translated narrow slot, absolute tolerance, active native
geometry vs preview, bounded seam gap, invalid/cancelled inputs and a saved-graph
round trip with absent legacy parameters.

Local runtime: GitHub clone failed DNS; cargo/rustc unavailable in PATH.
No Rust compilation, fmt, clippy or tests have been run locally.
Keep draft until hosted Check succeeds on the exact head and run the saved-graph
regression with appended default input ports. Do not claim Rhino equivalence.

## Remaining region tasks

PR #930 currently exposes Union/Difference/Intersection, but no XOR variant.
The XOR implementation and test proposal is recorded in the #930 discussion
(comment 7482272869). Coordinate native Clipper64 XOR plus regression tests there; also certify
curved boundaries, near-contact output topology and tolerance error budgets.
No changes to #930 or the 3D solid, intersection, hatch or offset kernels here.
