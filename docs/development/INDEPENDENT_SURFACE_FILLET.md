# Independent constant-radius surface fillet (increment, #259 / #407)

Public Rust API: `nodes::surface_kernel::face_fillet::fillet_surfaces`.
Two independent **untrimmed** mathematical Surface inputs, no selected shared edge, no dependencies.
The caller supplies normalized UV picks, explicit normal sides, radius, distance/angle tolerances
and two slicing-plane positions. The guide direction must be monotone along the desired centre rail.
Outputs a chain of rational tensor-product NURBS patches, unwrapped UV contacts and maximum sampled
position, radius, normal-angle and offset errors. Inputs are immutable.

The solver intersects the two signed normal offsets in successive guide planes, with analytic
normal derivatives, column scaling, pivoted Newton and bounded residual-decreasing backtracking.
Nonperiodic UVs are constrained; periodic ones stay unwrapped for branch tracking.
The arc rows are rational quadratics; longitudinal cubic Hermite interpolation shares homogeneous
endpoint derivatives. Independently solve contact at quarter/middle stations and compare the
candidate against the reference circular section, actual support contact, and tangent planes.
Bounded refinement: 4, 8, 16, 32, 64 intervals; 40 Newton iterations and 12 line-search trials.
A finite sampled check is not a mathematical global error certificate.

Comparison: [Rhino 9 FilletSrf](https://docs.mcneel.com/rhino/9mac/help/en-us/commands/filletsrf.htm)
and [Rhino 9 surface fillets](https://www.rhino3d.com/features/surface-fillets/).
Rhino offers automatic trimming/joining and continuation across tangent faces; those are not
provided here. No claim of Rhino-level parity. Explicit seeds select a local branch; global
branch enumeration, closed or nonmonotone rails, arbitrary trim loops, support extension,
self-intersection certification, automatic trim/join and node UI wiring remain future work.
No modifications to shared edge/variable fillet, chamfer, intersection, or basis kernels.
Existing PR #856 addresses the edge-based solver and does not provide this API; #833 covers variable radius.

Tests: orthogonal planes (analytic quarter cylinder, independent dense probes), boundary refusal,
parallel degeneracy, NaN, cancellation, cylinder/plane positive and negative branches and periodic
seam crossing. Run `cargo test --locked --lib surface_kernel::face_fillet`.
Local Rust toolchain and GitHub direct clone were unavailable at submission: no local Rust test,
fmt, Clippy, Rhino execution or performance result is claimed. Draft pending hosted CI.
