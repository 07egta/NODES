# IGES asymmetric NURBS preservation audit

Baseline main: `ce63f51c848f4d91eea199396165a292f2e11f2d`. Test-only draft; no codec, STEP, surface math, or CI changes. Do not merge while qualification is incomplete.

## Independent fixture

Both ASCII fixtures use IGES 5.3 fixed-width 80-column records, millimetres and a non-unit knot domain. Neither is produced by the NODES writer. The sheet is a Type 128 rational surface with U degree 2 / V degree 1, a 4×2 control net, U knots (2,2,2,4,6,6,6), V knots (-3,-3,1,1), weights 1 on y=0 and 2 on y=4. The solid adds five matching natural faces. U is a quadratic Bézier graph with one inserted knot at the midpoint: x=10t, z=3+20t(1-t); V is a rational reparameterisation of y=0..4. The knot insertion does not change geometry. Analytic extrema (0,0,0) to (10,4,8); volume 760/3 mm³. The fixture deliberately does not involve trims, units conversion, directory transforms, or mixed carrier seams.

## Acceptance and limits

- Independent source fixture: fixed record widths and decoded numeric fields checked at authoring time.
- Import: verify exact raw degrees, knots, multiplicities, control points and weights at the IGES translator boundary; verify a single open body from the public kernel importer.
- Solid: verify closed classification, six source faces, bounds and analytic volume (1.3 mm³ tolerance for numerical integration); reimport actual IGES export and check B-rep entity presence (186/502/504/508/510/514).
- Export: verify the actual Type 128 roof and both Type 126 arch curves, including control points, degrees, expanded knot multiplicities and normalized weight ratios. Affine knot changes, axis swap/reversal and common weight scale are permitted; this is a representation fidelity audit, not just geometry equivalence. A geometry-preserving alternative representation may fail the strict test; record that separately rather than silently weaken it.
- Standalone curve export and open shell export are not claimed: the public IGES writer selects closed solid STEP entities. The open sheet is tested for import only. No annotation/dimension entities claimed.
- Distinct from #1097 (record validation), #840 (writer hardening), #1432 (trimmed sheet), #1562 (transforms/standalone curves), #1729/#1736/#1740 (mixed boundaries, units/partial import). No existing PR files changed.

Run `cargo test --locked --test iges_asymmetric_spline_audit -- --nocapture`. Local Rust execution unavailable (no toolchain and no direct GitHub network); no claim of Rust test pass or external CAD validation. Candidate SHA-specific official Check results belong in the draft conversation.
