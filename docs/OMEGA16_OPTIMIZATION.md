# Grasshopper Expansion Ω16 — Constraint / Optimization / Iteration

## Scope and provenance

Baseline: `b7cce51949ef229eb655bd004d87ee9880d739ac`. Independent Rust implementation, no additional dependencies and no vendor plugin code copied.

| Feature | Reference classification | NODES status in this candidate |
| --- | --- | --- |
| Constraint System | GH2 standard Params/Util | Existing ExactSketch / SolidCraft sketch solver; no GH2 file or UI parity claim |
| Distance, coincidence, angle, parallel, perpendicular, tangent, concentric, length/radius/diameter | Existing sketch rules, GH2 constraint-system concepts | Existing ExactSketch text commands; symmetry and independent constraint-value nodes remain follow-up |
| Loop Repeat, Loop Iteration, Loop Break | GH2 standard Params/Util | Bounded scalar feedback nodes; not arbitrary subgraph loops or GH2 port parity |
| Evolutionary search / simulated annealing | Galapagos-inspired optimization | Independent scalar simulated annealing; genetic algorithm not implemented |
| Physical constraint relaxation | Kangaroo-inspired | Existing physics nodes; no equivalence claim |
| Parameter sweep, projected numerical gradient, 2-objective Pareto filtering | NODES independent extensions | Implemented within the limits below |
| Least squares, PSO, GA, general constrained/multiobjective optimizer, persistent state | NODES planned | Not implemented in this candidate |

Primary GH2 reference:
https://www.rhino3d.com/docs/grasshopper2/specs/
https://www.rhino3d.com/docs/grasshopper2/specs/0000000044a9443fa00dafaeb60830ca.html

## Contracts

- Expression search minimizes a bounded one-dimensional objective f(x); y/z/w are zero. Result is the argument x, not the objective value.
- Grid search evaluates both endpoints if samples >= 2; one sample evaluates the lower endpoint. Equal scores retain the first point.
- Gradient uses finite differences, projected bounds and bounded backtracking. Non-convergence is an explicit error; no global optimality guarantee.
- Simulated annealing uses a deterministic local RNG, best-seen candidate, and a cooling schedule. It is a heuristic, not a convergence certificate.
- Pareto takes two numeric lists on the same single tree path, aligned by index, and minimizes both; duplicate non-dominated candidates remain. Result indices are in original order.
- Repeat evaluates x = f(x,y), with y the zero-based step index. Until terminates on absolute successive-state change; lack of convergence is an error. State starts anew each evaluation; no graph cycle or persisted hidden state.
- Scalar settings require exactly one value on one branch. Branch broadcasting is intentionally not implicit for these adapters.
- 1–4096 iterations, 1–2000 ms local cooperative deadline, cancellation checked at each evaluation/iteration. Timeouts are errors, not cached as deterministic results. The existing background evaluator handles the nodes; no new thread per node.
- Time cap applies to the optimization kernel after ordinary graph input validation, not end-to-end project evaluation. The bounded Pareto sort cannot be interrupted inside the standard library sort.
- Formula parsing uses the existing bounded expression parser. Editing the formula invalidates its cached result.
- These are independent NODES implementations, not tested GH2-equivalent components.

## Verification

Example: `examples/optimization/01-bounded-search.morph`.
Tests: `cargo test --test optimization_iteration` and `cargo test --lib optimization_nodes`.
Run formatting, lint and workspace CI before merging. Local Rust compiler was not available during authoring; compilation and GUI operation have not been verified.
