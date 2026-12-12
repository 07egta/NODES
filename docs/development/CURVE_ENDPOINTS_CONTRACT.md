# Curve End Points analytic contract

Public GH1 contract: [End Points](https://grasshopperdocs.com/components/grasshoppercurve/endPoints.html) has one Curve input and two Point outputs, Start and End in that order. The fixtures are independently authored from control coordinates, elementary geometry and linear interpolation, not exported GH documents or measurements from Rhino.

The current main has CurveStart and CurveEnd selectors. Each returns one Point; the beta port registry exposes their Result/XYZ only. [#1119](https://github.com/07egta/NODES/pull/1119) already owns the node-local grouped Start (ID 4) / End (ID 5) adapter, with one analytic line test; that branch is not a dependency of this test-only PR. No competing component, port schema, reversal, NURBS evaluator or graph migration is introduced.

| Fixture | Independent expected behavior |
| --- | --- |
| Open line and open polyline | First and last oriented positions; reversing exchanges them. |
| Trimmed non-unit NURBS domain | Native interval [15,25] on a line over [10,30] gives (0,0,6) and (8,-4,2), even with unrelated preview points. |
| Rational quarter circle | (3,-1,2) and (1,1,2), swapped on reversal. |
| Closed polylines and exact circle | Both outputs contain the seam (6,-2,4), including reversal and implicit/explicit closing vertex. |
| Nearly closed open polyline | A representable nonzero endpoint gap is not snapped away. |
| Finite constant locus | Both positions equal (7,-3,2); NODES-specific behavior, not Rhino construction parity. |
| Malformed or wrong-type values | Empty/single-point curves, non-finite coordinates, non-curve, missing input and cancellation return errors. |
| Sparse mixed tree | Paths {2;7}, {9} (empty), {13;4}; one ordered point per input on each route. |

Coordinate tolerance is 1e-12 in the fixture's model units; the near-closed gap is checked independently with 1e-15 absolute error and non-equality. Integer graph fixture values are compared exactly. No geometry evaluation is used to generate the expected coordinates.

Run: `cargo test --locked --test curve_endpoints_analytic_contract`. After #1119 and native port integration, reuse these literals to test both aliases with grouped solve, assert IDs 4/5 and Point types, compare each lane and its empty branches, then route each lane to a separate destination. Do not confuse the existing two-selector graph regression with that missing grouped-port integration test. No Rhino/GH runtime or genuine GH fixture was run.
