# #1388 — geometry metamorphic contracts

Base inspected: 29305e2b9b9015ac1143966cab004438eed03623.
Tests: tests/metamorphic_geometry.rs. No production changes or dependency/lockfile changes.

## Contract

For a similarity T(p)=s Qp+t, s>0, Q orthogonal, d=det(Q) in {-1,+1}:

| Observable | Relation / applicability |
| --- | --- |
| Point, tangent | T(p); oriented unit tangent Qv (negated for traversal reversal). |
| Distances and length | s times the original; unit ray direction Qv gives ray distance scaled by s. |
| Area | s² (unsigned); no uniform factor for general affine shear/nonuniform scale. |
| Volume | s³ unsigned; d s³ signed for unchanged triangle winding; negated on winding reversal. |
| Centroid | T(c), for closed nonzero-volume geometry. |
| Curve curvature | unsigned k/s; affine parameter reset or reversal preserves locus and curvature at matched normalized parameters. |
| Oriented UV normal | d Qn for unchanged UV order; transposing UV flips it. |
| Surface curvature | Gaussian K/s²; signed mean and principal d H/s and d k/s, with principal values re-sorted; UV transpose reverses the sign again. |
| Intersection | mapped intersection set; PlaneIntersectionPoint returns the world-origin-nearest representative, so project the mapped point off the mapped line direction. Do not require the raw point to commute with translation. |
| Boolean | intersection and supported union are commutative as geometry, not necessarily ordering/IDs; difference is not commutative. Restricted box API tested only under signed coordinate permutations (not a generic rotated AABB). |
| Multiple outputs | Dispatch A/B must retain stable port identity, branch path, empty branch, and paired list/mask relative order; reversing both inputs reverses each partition, not swaps ports. Request order is not semantic. |
| Parameter edit | A→B→C→A warm evaluation must equal fresh evaluation and analytic value, not stale cache. |

## Reproduction and coverage

Run from repository root using the checked-in lockfile (the existing Check workflow tests root integration targets on Linux and Windows):

    cargo test --locked --test metamorphic_geometry -- --nocapture
    cargo fmt --all -- --check
    cargo clippy --all-targets --locked -- -D warnings

Fixed integer seeds 0–15, five transform modes each (translation, arbitrary rotation, reflection, scale, combined). Scale 0.25–4; bounded offsets; rational quarter circles, 16 quadratic NURBS convex/saddle coefficient combinations, planar patch, tetrahedral mesh, orthogonal plane intersections. Box case uses seeds 0–3 and exact axis permutations, plus cut/union and disjoint controls. A separate five-transform test calls solidcraft-kernel's native boolean and measure_mass on overlapping boxes and checks volume, area, centroid and noncommutative cut. Explicit minimal degeneracy fixtures cover collinear arc axes, singular surface, open mesh and unsupported/no-volume box intersection. Named outputs have distinct point identities and a nonempty and empty path. Each test is independently selectable by its Rust test name; failure messages on numerical assertions identify seed, transform, parameter and actual/expected values. Seed 0 and simple identity subfixtures are small deterministic reproducers; automated shrinking is not implemented.

Each scalar residual is abs(actual-expected)/unit, with the unit based on the feature (length, area, volume, inverse length, inverse square length or dimensionless), not world origin magnitude. Threshold 2e-7 is a conservative integration-test budget, not a modelling tolerance change. Nonfinite residuals fail, and the successful test logs report component sample count, p50, p95 and max normalized residual. No result is inferred from an unrun test. The negative controls exercise the comparator on wrong powers, sign, and translation; a separate test also invokes actual curve affine/evaluation with deliberately omitted translation/reflection, and compares the real reflected surface signed curvature against a wrong-sign oracle. Full production mutation injection is not claimed.

## Scope and dependencies

Existing independent tests include tests/plane_intersection_translation_regressions.rs, tests/surface_curvature_tests.rs, tests/tagged_dispatch_curve_transforms.rs, tests/multi_output_evaluation_regressions.rs and crates/sc-geom/tests/mesh_mass_translation.rs. Related open PRs #896, #995, #1280, #1297 and #1119 address implementation or component-specific contracts. This test-only suite does not replace those changes or the separate generated properties/fuzz/differential testing issues #1385–#1387. Uses std and the existing MIT OR Apache-2.0 project crates. No external fixtures, new dev dependencies, or CI gate weakening. Bounded deterministic loops; wall time must be measured by CI, not estimated as an executed result.

Limitations: no arbitrary general B-rep Boolean verification, no degenerate/tangent intersection assertion outside the stated domain, no extreme-origin/scale invariance where coordinates lose representability, no general nonuniform affine laws, no full Rhino comparison, no production mutation framework. The native B-rep test is limited to overlapping boxes; neither it nor the restricted ClosedSolid test certifies arbitrary B-rep geometry. This is additive regression coverage, not proof of correctness or full issue closure.
