# Graph evolutionary search

Refs #404, #170 and #408 (partial only). Base `b6adb9e7688104acc1971ac87c617ca8b9fc0699`. Independent of #667 (cluster loop), #859 (conditional expression), #369 (merged expression GA) and #669 (legacy aliases). CPU-only bounded optimizer. No new dependencies, engine, GPU, Maths, AI, registration or persistence changes. Existing OptEvolution and Pareto nodes are unchanged.

## Public Rust API

`nodes::optimization_nodes::evolution_search` exposes two synchronous entry points:

- `search(&config, cancel, evaluate)`: custom deterministic objective callback returning an Observation with measured objectives and constraints.
- `optimize_graph(&graph, &problem, &config, cancel)`: snapshot-based native graph evaluation using the existing Evaluator and its separate cache. The graph is never edited in place, and the returned candidates can be inspected before applying any gene values.

The graph adapter takes unconnected, enabled, non-baked Number node IDs as genes; the configured bounds must fit their declared input range. Objective and constraint node IDs identify one finite number in exactly one branch and one item. Multiple items/branches, empty outputs, evaluation errors, missing values and nonfinite values are rejected as failed candidates rather than silently converted to fitness values. It reuses graph_api::validate_safe; native graphs outside that conservative in-memory subset (including arbitrary scripts, external file adapters and clusters) are not yet supported. The entire validated graph is evaluated, including disconnected nodes; only requested target failures are treated as fitness errors. No new execution sandbox or GPU batching is introduced.

## Search and result semantics

- Continuous bounded variables: 1–32; 1–8 independently minimized/maximized objectives; 0–16 constraints with upper/lower/equality relation, absolute tolerance and positive normalization scale.
- Feasibility-first constrained dominance, then ordinary Pareto dominance for feasible designs. Infeasible designs are ordered by summed normalized violation; equal violations are tied. Failed evaluations are never represented by a sentinel fitness.
- SplitMix64 with explicit u64 seed, midpoint/lower/upper initialization, differential mutation in unit coordinates, crossover, bounded immigration and nondominated environmental selection with normalized crowding distance. Stable ties use the evaluation attempt ID. The candidate set is limited to 4–128 survivors (plus at most one batch of trials). This is an independently implemented heuristic; not a claim of Galapagos internal algorithm equivalence.
- The Pareto front consists of mutually nondominated feasible survivors, not an unbounded historical archive or a certified global Pareto set. Infeasible candidates never appear in it. No feasible result is explicitly represented by an empty front.
- Budgets: 1–100000 attempted evaluations (including failure), 1–2048 batches including initialization, and optional cooperative wall time up to 3600 seconds. A partial last batch retains completed results; cancelled in-flight results are discarded. Time budget starts after graph preparation; callbacks must cooperate. Neither blocking third-party calls nor panics are forcibly interrupted.
- Optional convergence: two-way feasible-front coverage under absolute objective tolerances over consecutive completed batches. This is a stagnation heuristic, not proof of optimality. No convergence is declared on an infeasible or empty front.
- Report includes termination reason, counts of attempted/failed/interrupted evaluations, full-batch count, bounded survivor population and Pareto front, per-batch feasible counts and objective-wise ideal values, and a bounded last failure message. Determinism is for the same seed, configuration and deterministic evaluator without time/cancel interruption, on the same numerical environment.

## Example

```rust
use nodes::model::{Graph, NodeKind};
use nodes::optimization_nodes::evolution_search::{
    Bound, GraphProblem, SearchConfig, optimize_graph,
};

let mut graph = Graph::default();
let x = graph.add(NodeKind::Number, [0., 0.])?;
let square = graph.add(NodeKind::Multiply, [100., 0.])?;
graph.connect(x, square, "a")?;
graph.connect(x, square, "b")?;
let config = SearchConfig {
    bounds: vec![Bound { lower: -5., upper: 5. }],
    ..Default::default()
};
let problem = GraphProblem {
    variables: vec![x],
    objectives: vec![square],
    constraints: vec![],
};
let report = optimize_graph(&graph, &problem, &config, &|| false)?;
assert_eq!(report.pareto_front[0].genes, vec![0.]);
# Ok::<(), String>(())
```

## Validation and remaining work

Eight authored tests in `src/optimization_nodes/evolution_search/tests.rs` cover shifted sphere accuracy and seed replay, constrained maximum/equality/lower limits, mixed-direction Pareto tradeoffs, exact partial budgets and failures, cooperative cancellation/deadline, convergence and validation, graph snapshot accuracy and immutability, and failed/nonscalar graph outputs. Run:

```sh
cargo fmt --all -- --check
cargo test --lib optimization_nodes::evolution_search --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

Local environment has no Rust toolchain and cannot resolve github.com for a clone. These tests were authored but not executed locally. CI, format/lint, performance and desktop validation remain required. No measured performance gain or verified Galapagos parity claimed. A desktop solver dialog, discrete slider support, bounded archive beyond the survivor front, advanced convergence metrics, graph capability expansion and end-to-end GUI verification remain follow-up work. Do not close the three umbrella issues or merge without verified gates.
