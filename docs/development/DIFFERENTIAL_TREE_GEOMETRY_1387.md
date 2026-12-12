# Differential validation: #1387 / #210 / #409

Baseline main: `29305e2b9b9015ac1143966cab004438eed03623`. This is a supplement to #370 and #1153, not a replacement for their numerical matrix. No Rhino/Grasshopper execution or proprietary reference capture was available. No new dependency, product code, shared CI, or persistence contract change. MIT OR Apache-2.0 repository licensing; original small synthetic test inputs only.

## Scope and provenance

| Reference | Family / version / ID | Evidence |
|---|---|---|
| [Primer 3rd ed., §1.4.6.4 and §1.4.6.7](https://modelab.gitbooks.io/grasshopper-primer/content/1-foundations/1-4/6_list-management.html) | GH1; exact build and GUID unknown | Public teaching text: positive shifts remove the first element without wrap; cyclic Boolean masks. |
| [Primer appendix](https://modelab.gitbooks.io/grasshopper-primer/content/appendix/A-1/0_index-of-components.html) | GH1; exact build and GUID unknown | Contradictory positive-shift direction. Retained as unresolved, not silently discarded. |
| [Primer tree tutorial](https://grasshopperprimer.com/en/1-foundations/1-5/3_creating-data-trees.html) | GH1; exact build/GUID unknown | 1/0 Boolean syntax. |
| [McNeel guide §2.4](https://developer.rhino3d.com/guides/grasshopper/gh-algorithms-and-data-structures/data-structures/) | GH1; updated 2024-07-15; exact build/GUID unknown | Repeat last item, truncate, Cartesian combinations. |
| [Data Matching](https://www.grasshopper3d.com/page/data-matching) | GH 0.9 historical; exact build/GUID unknown | Example of deepest master path and incremented final index. |
| [Dispatch GH1](https://grasshopperdocs.com/components/grasshoppersets/dispatch.html) | GH1; exact build/GUID unknown | A=true, B=false. |
| [Dispatch GH2](https://www.rhino3d.com/docs/grasshopper2/specs/0000000035d24bca8416ce8b1bd505cc.html) | Rhino/GH2 9.3.26336.6001, export 2026-12-02; 00000000-35d2-4bca-8416-ce8b1bd505cc | Auto-generated public description; True/False output assignment only. No GH2 solver/mask repetition parity inferred. |
| [Expand GH2](https://www.rhino3d.com/docs/grasshopper2/specs/0000000097e941db8ff90a49b27bd09c.html) | Rhino/GH2 9.3.26331.6001, export 2026-11-27; 00000000-97e9-41db-8ff9-0a49b27bd09c | Explicit method 1 = trailing repeat; not evidence of GH2 automatic matching. |
| Closed-form polynomial, rational quarter circle | Mathematics only, no GH GUID | Independent analytic formulas. |

The GH2 page versions above differ from each other and from the repository's 9.3.26329.6001 index. They are separate observations, not a combined executable build. GH1 exact build/GUID and all runtime measurements remain unknown; use the existing compatibility catalog and #1153 capture schema to archive them.

## Difference inventory (static inspection, not test results)

| Minimal input | Independent/public expectation | NODES main source trace | Status |
|---|---|---|---|
| Shift [1,2,3,4], S=+1, W=true | [2,3,4,1] in Primer body; [4,1,2,3] if appendix literal | [2,3,4,1] | Conflicting public descriptions; GH runtime NOT_RUN |
| Same, S=+1, W=false | [2,3,4] in Primer body; appendix direction would drop tail | [2,3,4] | Public-body agreement by inspection; GH NOT_RUN |
| Same, S=-1, W=false | [1,2,3] under body rule | [1,2,3] | GH NOT_RUN |
| Cull [1,2,3,4,5], mask [1,0,0] | [1,4]; Dispatch A=[1,4], B=[2,3,5] | True/nonzero retains; named A/B already exist | Runtime NOT_RUN |
| Short [1,2] / [10,20,30] | (1,10),(2,20) | Matching truncates | Runtime NOT_RUN |
| Long same | (1,10),(2,20),(2,30) | Last item reused | Runtime NOT_RUN |
| Cross same | All six pairs | Last input fastest (NODES order policy) | GH order/version NOT_RUN |
| A paths {0;0},{0;1},{0;2}; B path {0;1;0} | GH 0.9 public example: {0;1;0},{0;1;1},{0;1;2} | NODES picks greater branch count first: {0;0},{0;1},{0;2} | **Documented historical path discrepancy**, values can still match; modern GH1/GH2 NOT_RUN |
| Cubic C(s)=(s,s²,s³), s=(u-2)/4 | C, dC/du, d²C/du² | Native NURBS derivatives | Analytic test only; runtime NOT_RUN at authoring |
| Rational quarter circle | Point, radius and trig angle | Native NURBS evaluation | Analytic test only; runtime NOT_RUN at authoring |

Mixed-depth repro: values A=10,20,30 and B=1. The documented historical output paths differ even if the ordered additions are 11,21,31 in both systems. Do not change the shared branch-path policy in this audit: native evaluator and matching work is pending, and current licensed GH capture is necessary to determine the right versioned topology. The probe prints path equality separately; its test pass is **not** a GH path-parity pass.

## Executable supplement

`tests/differential_tree_geometry_oracles.rs` exercises:
- 34 saved graph settings (signed offsets -8..8, with/without wrap), three sparse paths, native Dispatch A and B plus Cull output, compared with stepwise queue movement and a Boolean stream oracle. Empty output branches and singleton inputs are NODES policy checks; actual GH topology remains unknown.
- 125 triples of input lengths, 375 matching cases. Expected tuples are independently padded/zipped or built by nested loops. The Cartesian ordering check is NODES-specific, not GH2 parity.
- GH 0.9 mixed-depth public example: exact ordinal input values; report path discrepancy without converting it into a pass for GH equivalence.
- Cubic on native knot domain [2,6], three scales, 33 dyadic samples per scale; absolute coordinate/derivative tolerance 2e-12 times scale. Expected derivatives are elementary polynomials with the chain rule. Out-of-domain/nonfinite parameter rejection is NODES safety behavior, not Rhino semantics.
- Quarter circle at three radii, 33 dyadic samples per radius; absolute tolerance 2e-12 times radius, using trigonometric coordinates and radial distance.

The new test does not call NODES to compute expected results. Actual output, expected output and context are available in assertion diagnostics, and mixed-depth topology is printed separately with `--nocapture`. No automatic GH compatibility percentage is computed. #1153 already owns the 20-node / 29-case reference matrix and licensed capture/report tooling; no duplicate matrix or capture schema is added here.

## Reproduction

From a clean exact checkout:
```text
git rev-parse HEAD
rustc --version --verbose
cargo fmt --all -- --check
cargo test --locked --test differential_tree_geometry_oracles -- --nocapture
cargo test --locked --test grasshopper_coverage
cargo test --locked --test data_tree_contracts
cargo test --locked --test dispatch_named_ports
cargo clippy --all-targets --locked -- -D warnings
```

Existing Check runs all-target tests, formatting and Clippy; branch push under develop/** triggers the exact branch-head run. Pull-request checkout may instead test a synthetic merge commit: record checkout SHA separately. Local authoring container has no Cargo and cannot resolve github.com; Rust execution, Windows and licensed Rhino measurements are NOT_RUN locally. Use CI results tied to the actual submitted SHA, never an older green check. Do not close the umbrella issues or merge until remaining evidence and shared changes are reconciled.

## Overlap

- #370: merged hand-calculated golden values; Shift rotation alone cannot discriminate direction; Cull complement alone cannot discriminate true/false polarity.
- #1153: pending numeric matrix including directional alternatives, capture/report tooling (head 13c1fa103ad9408368b4ffde4d9992c5402e7a99; associated Check 47842475958 succeeded). Reuse after integration; not a test of this head.
- #1003 and #1207: competing list-adapter changes; do not implement or merge either here.
- #1119 and #1232: grouped output and Dispatch work; existing named ports only, no competing changes.
- Existing data_tree_contracts, dispatch_named_ports, multi_output_evaluation_regressions, curve_length_precision: focused existing safety/contract fixtures; supplement covers composed shifted outputs and a different cubic native-domain polynomial.

Real GH capture for #210 (20 actual representative components), modern GH1/GH2 mixed-depth path comparison, fractional shifts and non-Boolean coercion, and geometry-specific Rhino model tolerance remain open. No proprietary file or SDK is included.
