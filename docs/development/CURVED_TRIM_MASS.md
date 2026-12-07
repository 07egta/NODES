# Curved UV trim mass quadrature (#259, #407)

## Scope
PR #860 owns polygonal UV scan bands, holes and periodic polygonal charts.
This independent increment integrates authored rational Bezier UV spans (degree
1–7) without converting them into straight chords or changing existing mass
routes. PR #980 owns surface evaluator optimization; this code only calls the
existing surface evaluation and first-partial APIs. Mesh, topology, tolerance
policy and desktop nodes are unchanged.

Input is a caller-validated region with simple, nonintersecting closed loops
and explicit outer/hole roles. Endpoints must match exactly. The positive-weight
control hull of the whole region must lie inside one native surface knot
rectangle. Crossing interior knots or a periodic seam is refused rather than
silently approximated. A caller that already has valid seam/knot-split regions
can integrate them separately using one common reference and sum the moments.
No automatic trim extraction, splitting, nesting validation, closed-shell
certification or ExactArea/ExactCentroid/Volume wiring is included.

## Mathematical method
For loop span C(t) and anchor A, use the signed fan
Q(t,r)=A+r(C(t)-A), 0<=t,r<=1. Its Jacobian with respect to (r,t)
is r det(C-A,C'). The integral over this fan equals the oriented boundary
region integral by Green's theorem, also for nonconvex loops. An extra UV-area
component resolves loop traversal; the explicit role supplies its sign.
The surface Jacobian is S_u x S_v (including normalized UV chart factors).
Integrate area, relative area moments, oriented area, and signed flux
(S-reference) dot n / 3. Volume first moments use
(S-reference) ((S-reference) dot n) / 4. For a valid consistently oriented
closed shell, sum signed volume and volume moments before dividing. Open face
fluxes are not volumes.

Rational trim evaluation uses the existing homogeneous Bezier evaluator and
the quotient rule. The support is localized and scaled in homogeneous
coordinates; common reference and length scale are explicit. Paired 3/5 Gauss
rules, seeded intervals, compensated sums and a roundoff indicator estimate
errors per component. Local relative tests are followed by a global signed
sum test to avoid claiming convergence after cancellation. Work/depth limits,
cancellation and invalid/nonrepresentable results return errors. Weight ratios
below 1e-4, unresolved loop orientation and unresolved area are refused.
The estimates are not certified bounds; do not claim exact CAD parity.

## Reproduction
- cargo test --locked -p solidcraft-geom --test curved_trim_mass
- cargo test --release --locked -p solidcraft-geom --test curved_trim_mass curved_trim_mass_timing -- --ignored --nocapture
- cargo fmt --all -- --check
- cargo clippy --locked -p solidcraft-geom --all-targets -- -D warnings

Tests cover analytic rational annuli (including reversed loops, holes, small
scale and large translation), a nonplanar parabolic patch, closed cylinder
flux and centroid, independent islands and invalid/budget/cancel cases.
Timing reports medians, actual sample slots and analytic residual. No speed
ratio or Rhino equivalence is asserted. Native CI is required.
