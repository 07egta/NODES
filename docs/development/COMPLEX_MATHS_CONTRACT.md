# Complex Maths — blocked typed integration and executable contract

Audited main: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5` (2026-12-08 JST).

## Current implementation and scope

- [Value and DataType](https://github.com/07egta/NODES/blob/1daf5712ac431d53aad5bdc8fa8db1e64cde10f5/src/model.rs): finite scalar Number, geometric Point and other geometry/job values; no complex type. Value::number only accepts finite Number.
- [gh_maths](https://github.com/07egta/NODES/blob/1daf5712ac431d53aad5bdc8fa8db1e64cde10f5/src/gh_maths.rs), [math_nodes](https://github.com/07egta/NODES/blob/1daf5712ac431d53aad5bdc8fa8db1e64cde10f5/src/math_nodes.rs), gh_nodes, gh_gaps, gh_gaps2, gh_extra and gh_params_mesh: no complex-specific entries found. The checked GH catalog does not list the complex nodes either; it is not a complete upstream inventory.
- A genuine complex item cannot currently pass along a typed wire or remain one item in a Data Tree. A Point, two list items or an untagged pair would silently change type, item cardinality, geometry acceptance or port semantics. Do not implement these as substitutes.
- Open PR search: no result for complex in:title; body search matched unrelated #1226, #871 and #1231. Maths title search found #871, #1187 and #1233. This change is confined to a new test, fixture and document; no shared files edited. Searches are not proof of absence of every concurrent branch.
- No production code, dependencies, Cargo.lock, node registration, GHX, evaluator, Data Tree, multi-output API, or workflow changes. No main merge.

## Public Grasshopper evidence

- [GH1 SDK Complex](https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.types.complex/): independent complex number with real/imaginary components, argument and modulus.
- [GH1 SDK GH_ComplexNumber](https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.types.gh-complexnumber/): typed wrapper, distinct from real scalar and point; public docs explicitly reject NaN components.
- [Grasshopper Maths catalog](https://grasshopperdocs.com/addons/grasshopper-maths.html): Create Complex, Complex Components, Complex Conjugate, Complex Argument and Complex Modulus, plus generic arithmetic operators.
- [AppliCraft Maths component reference](https://www.applicraft.com/ghcp_maths/): argument output in radians and separate real/imaginary outputs.

The published descriptions establish operations, not all edge behavior. No Rhino/Grasshopper runtime was available. Exact operator overload/promotion, port IDs/defaults, branch-cut convention, zero argument, non-finite results, GHX GUIDs and mixed type behavior are unverified. No standalone polar-form GH component is asserted; polar conversion is a proposed NODES extension.

| Operation | Future typed contract (names descriptive, not GH port IDs) | Main |
| --- | --- | --- |
| Create Complex | Real Number, Imaginary Number -> Complex | blocked |
| Complex Components | Complex -> Real Number and Imaginary Number, independent outputs in that order | blocked |
| Addition/subtraction/multiplication/division | Complex x Complex -> Complex; explicitly promote finite Number to (x,0) in these operations only, subject to GH runtime confirmation | blocked |
| Complex Conjugate | Complex -> Complex | blocked |
| Complex Modulus | Complex -> Number | blocked |
| Complex Argument | Complex -> Number radians | blocked |
| Polar (extension) | Complex -> radius and angle; radius, angle -> Complex | blocked |

## Proposed isolated design after type-owner review

1. Add an actual Cartesian pair (f64 real, f64 imaginary) as a dedicated typed value; one pair is one item, not a list. Keep scalar Number and geometry Point behavior unchanged. Introduce explicit real-to-complex promotion only at supported numeric operation inputs. No imaginary-component dropping through Value::number.
2. Put arithmetic in a local module with finite-input/output validation and explicit zero-divisor errors. Use hypot for modulus and atan2(imaginary, real) for argument. Design exponent-scaled complex division and multiplication to avoid preventable range loss; test mixed scales, cancellations and subnormal rounding before production. Test-only reference here covers only the fixture's range and is not that production algorithm.
3. Provisional NODES policies (not claimed GH parity): reject non-finite components/results, reject zero divisors (including signed zeros), reject undefined argument of zero, use signed atan2 branch cut [-pi, pi], reject negative polar radius; allow zero radius with finite angle. Overflow is an error. Underflow/rounding policy for nonzero results remains open.
4. Coordinate the shared type integration with model/persistence/CLI/MCP/cache/typed-port owners. Verify stable port IDs, complete serialization round trips, list/tree item preservation, real arithmetic backward compatibility, explicit errors and no geometry acceptance. Add runtime GH1 fixtures for defaults and edge cases before asserting compatibility. Do not invent GHX IDs.

## Independent analytical fixture

`tests/fixtures/complex_maths_contract.json` is reusable expected-value data, with Cartesian pairs in real/imaginary order. In polar operations the pair means radius/radians. Binary inputs concatenate the two Cartesian pairs. The expected entries were chosen analytically (3-4-5 triangle, exact integer products and quotients, known angles and equal-scale quotients); they are not snapshots of a NODES evaluator. Exact zero is required unless an explicit absolute tolerance accounts for trigonometric rounding. Nonzero values use relative tolerance 2e-14. Error labels are proposed NODES policies, not GH messages.

`cargo test --locked --test complex_maths_contract`

The integration test verifies fixture consistency against a test-only reference and covers nonfinite inputs and signed-zero branch cuts separately. It never calls a production complex evaluator because one does not exist. Passing this fixture is not evidence that GH complex nodes are implemented. The standard Check workflow runs all targets on Linux/Windows; report the PR head and actual run/step conclusions separately, not older SHA success.

Local environment has no Rust compiler/Cargo and cannot clone the repository. All 50 JSON cases were checked using a separate JavaScript reference in the authoring session; this is not Rust compilation or GH runtime validation. Rust CI remains unverified until exact-head workflow evidence is retrieved.
