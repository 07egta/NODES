# IGES transform and independent-entity audit (partial #261)

Base: `29305e2b9b9015ac1143966cab004438eed03623`. Original, synthetic IGES 5.3 fixed-record fixtures; no third-party geometry copied. Fixtures and test are licensed under the repository's MIT OR Apache-2.0 license.

## Scope and coordination

The existing IGES translator and exporter share a STEP geometry path. No codec, STEP implementation, common geometry, general trim or assembly code is changed here. Open overlapping work: #603 (named units), #580 (mirrored arc), #576 (ellipse), #615 (linear trim), #515/#719 (surface references), #840 (spline export and sheet loss), #1097 (fixed records), #1432 (trimmed rational sheet). Do not claim their results or merge them as part of this audit. This PR adds only independent fixtures and strict contract checks outside those files.

## Static audit, not execution evidence

| Entity / feature | Import path on base | Export / limitations |
|---|---|---|
| 100, 102, 104, 110, 126 | Model-space boundary/generatrix curves; canonical ellipses only in this base | Curves as B-rep edges; independent curve roots not supported |
| 128 | Rational/polynomial control net and knots; natural boundaries; restricted natural rectangle only bilinear | Spline faces in solid export; sheet loss/rejection being addressed separately in #840 |
| 108, 190, 192, 194, 196, 198, 120, 122 | Analytic support surfaces when referenced by topology | Analytic and revolution/extrusion conversion via existing STEP path |
| 141, 142, 143, 144 | Model-space trim chains; UV can orient a model curve, but UV-only 142 rejected | Explicit topology, not a guarantee of original UV parameterization or IGES entity identity |
| 186, 502, 504, 508, 510, 514 | Manifold solid, vertex/edge/loop/face/shell data | Manifold solid and void shells; independent open sheets not qualified |
| 124 | Nested transform, dimensional translations; wrong referenced type currently falls back to identity, excessive recursion returns identity | Export writes analytic frames, not a guarantee of authored transform-chain preservation |
| Global 14/15 | Numeric unit flags; named-unit subset, defaulted inch; model scale not qualified | Export uses mm; unit name/scale metadata not round-tripped |
| 308, 408, 402 | Existing group/subfigure support (some forms) | Assembly preservation outside scope |
| 118, 130, 140 | Ruled surface/offset curve/offset surface explicitly unsupported when used | Not qualified |
| compressed/binary IGES | Rejected | Not qualified |

The table is based on inspection of [iges_in.rs](../../crates/sc-kernel/src/iges_in.rs), [assembly.rs](../../crates/sc-kernel/src/iges_in/assembly.rs) and [iges_out.rs](../../crates/sc-kernel/src/iges_out.rs) at the base. This is not a general IGES conformance certificate; standalone unsupported entities mixed with readable geometry can be silently discarded. No tessellated representation is certified as precise NURBS.

## Original fixture oracle

All records have 80 ASCII columns, numbered S/G/D/P/T sections and parameter ownership pointers. Global length unit is inch; model scale 1. Type 128 is a degree (1,1) rational surface with knots [2,2,5,5] and [-3,-3,1,1]. Its local control net, in IGES U-fast order, is (0,0,0),(2,0,0),(0,3,0),(2,3,0) with weights 1,2,3,4. Child Type 124 rotates +90 degrees about Z and translates (10,20,0); parent translates (1,2,3). In mm, expected control points in STEP U-row order are 25.4 times [(11,22,3),(8,22,3),(11,24,3),(8,24,3)]. Rational midpoint is 25.4 times (8.9,23.2,3). Test checks emitted referenced points and knots/weights, not just entity counts. This qualifies translation only, not end-to-end downstream kernel evaluation or external CAD interoperability.

- nested-inch-rational.igs: positive control; expected exact rational carrier.
- wrong-transform-type.igs: DE transform points to Type 110; must diagnose, never accept identity silently.
- cyclic-transform.igs: Type 124 points to itself; must diagnose, never truncate silently.
- standalone-curve.igs: authored Type 126 rational quadratic quarter-circle wire; standalone support not implemented, must report.
- mixed-sheet-curve.igs: same supported sheet plus independent wire; must reject or report dropped curve until standalone wires are preserved.

The positive nested-surface test also checks that a shell, edge loops and rational boundary curves are emitted. A separate tilted-cylinder export test checks Type 100/124 references, Type 192 and manifold B-rep topology (186, 502/504/508/510/514), then uses an independent analytic volume and world-axis bounds oracle. These are tests, not measured pass results; the cylinder is defined by radius 2.5 mm, height 10 mm, axis (0,0.6,0.8) and base (7,-11,13) mm. The bounds tolerances allow for measurement/tessellation, not a claim of exact B-rep evaluation.

Three strict tests are predicted to expose base defects (wrong type, cycle, mixed loss). They are intentionally NOT ignored or marked expected success. If confirmed by CI, keep draft and hand off the focused transform/loss fixes to the IGES translator owners. Future genuine wire support requires a positive geometry check replacing the temporary diagnostic contract. A separate JavaScript record-structure check of the five actual committed fixture blobs passed: 5/5, 67 records total, 80-column width, section sequence numbers, DE/PD type and ownership pointers and terminator counts; the nested surface's stored knots, weights and control net were read back. This does not execute the NODES translator. No external CAD or native Rust execution was available in this session. Only actual exact-head CI logs may establish pass/fail.

Run `cargo test --locked --test iges_transform_contract -- --nocapture` from the root. Existing PR Check workflow also runs root integration tests; check the PR head and merge SHA separately. No merge requested.
