# OPEN SOURCE EVOLUTION Ω01 — Graphene architecture adaptation

## Source and licensing

Reviewed Graphite at [d8b9f67adb89283677de7c36b6945eba63befbf6](https://github.com/GraphiteEditor/Graphite/tree/d8b9f67adb89283677de7c36b6945eba63befbf6).
Its workspace manifest declares MIT OR Apache-2.0 and both license texts are present.
NODES also declares MIT OR Apache-2.0. This patch is an independent Rust implementation based on architectural ideas; no upstream source text, assets, dependency or license file is copied. Before any future source-level port, review per-file provenance and preserve applicable copyright/license/NOTICE and modification notices.

Reviewed components:
- [Node architecture](https://github.com/GraphiteEditor/Graphite/blob/d8b9f67adb89283677de7c36b6945eba63befbf6/node-graph/README.md): typed generic node trait, macro-generated metadata and inspector, serializable document.
- [Flattening and dead-node pass](https://github.com/GraphiteEditor/Graphite/blob/d8b9f67adb89283677de7c36b6945eba63befbf6/node-graph/graph-craft/src/compiler/flatten.rs): output-rooted pruning and nested networks. The reviewed compiler currently comments out the call to remove_dead_nodes; this is inspiration, not a claim that Graphite enables the pass by default.
- [Lowering](https://github.com/GraphiteEditor/Graphite/blob/d8b9f67adb89283677de7c36b6945eba63befbf6/node-graph/graph-craft/src/compiler/lowering.rs): exports lower to runtime networks.
- [Registry](https://github.com/GraphiteEditor/Graphite/blob/d8b9f67adb89283677de7c36b6945eba63befbf6/node-graph/libraries/core-types/src/registry.rs): node metadata and flags.
- [Dynamic executor](https://github.com/GraphiteEditor/Graphite/blob/d8b9f67adb89283677de7c36b6945eba63befbf6/node-graph/interpreted-executor/src/dynamic_executor.rs): resolved types, runtime reuse and output handles.
- [Runtime delta](https://github.com/GraphiteEditor/Graphite/blob/d8b9f67adb89283677de7c36b6945eba63befbf6/node-graph/graph-craft/src/runtime_delta.rs): structured edit events.

Graphite's graph-craft crate depends on image/vector/rendering/application IO crates and the reviewed workspace targets Rust 1.98, while NODES declares 1.88. Do not import the full dependency graph.

## Phase 1: explicit output-directed evaluation

`demand_eval::OutputPlan` validates the existing document, walks upstream wires from requested IDs, deduplicates shared dependencies and holds an immutable borrow of the graph. `DemandEvaluator` builds a temporary evaluation graph and calls the existing evaluator with its own cache. Native node types, IDs, cluster definitions, Data Tree paths, error propagation and cancellation are unchanged. No save format, UI, node registration or Cargo dependency changes.

This is a library API, not a change to default desktop or CLI behavior. It is deliberately opt-in: omitted branches do not execute, including side effects; aggregate resource limits apply to the selected graph, so whole-graph results under budget pressure are not a promised equivalence. Reachable cluster internals still use existing full cluster evaluation. Planning validates the whole graph and is bounded by the existing document limits; it does not yet support cancellation during planning. Cloning definitions and nodes incurs overhead. No performance claim until benchmarks run.

## Coordination

Related #262 (typed IR/graph compiler), #260 (structured control flow), #258 (Data Tree) and #202 (multi-port). Open PRs #251 (adjacency), #242 (registry/runtime), #236 (bounded engine), #238 (determinism) and #257 (performance evidence) already modify core runtime/model behavior. Avoid competing changes to those files. This patch only adds a module and exports it from lib.rs.

Later work: unify registry metadata using existing NodeKind::spec, typed ports and conversion contracts, then incrementally lower clusters and graph deltas. Classify node purity and effects before automatic dead-code elimination; preserve full evaluation fallback and existing Data Tree contracts. Do not introduce a separate node library, generic runtime or file format until core PRs converge.

## Verification

Added four unit tests for shared dependencies/multiple targets/cache/Data Tree equivalence, malformed/unknown/empty input, error/cancellation and cluster/sparse-ID handling. Run:

```sh
cargo fmt --all -- --check
cargo test --lib demand_eval::tests
cargo clippy --all-targets -- -D warnings
```

Full build/test/Clippy and measured performance are pending CI; this environment has no Rust toolchain or direct GitHub network access.
