# Typed function graphs (experimental Rust API)

Refs #260, #404 (function-contract portion only). Baseline: `b6adb9e7688104acc1971ac87c617ca8b9fc0699`.

NODES' existing Cluster stores one primary output and up to eight input slots, including shared targets. `function_graph` wraps a validated existing `ClusterDef` and its transitive dependencies as a standalone immutable function definition. It does not register a new node or change the legacy Cluster schema, normal .morph, .morphpart, Data Tree, evaluator scheduling, or expression/loop implementation.

## Contract

- `FunctionRef { id, major, minor }`: exact, case-sensitive identifier and revision; major starts at 1. Registering an already used identity in a `FunctionLibrary` fails. Multiple revisions can coexist. No silent fallback or migration.
- `FunctionInput { name, slot, kind, default }`: one stable name for each root exposed slot. Type declarations must be acceptable to every fan-out target, including nested Cluster slots. All actual values are checked, not only the first tree item. An absent default means required; explicitly passing an empty tree is different from omitting an argument.
- Portable defaults: finite scalar Number, finite Point, or EmptyTree. Numeric defaults also respect declared numeric port ranges and integer restrictions throughout nested bindings. Arbitrary geometry/tree defaults are not serialized in this increment; full runtime Tree arguments remain supported.
- `FunctionOutput { name, node, kind }`: up to 32 independently named primary inner-node results from one invocation. Dynamic output kinds may be narrowed but are checked against the actual result. Duplicate output names/nodes are rejected. These are multiple function outputs, not native secondary socket IDs of an inner component.
- Input/output names are separate namespaces, exact case, nonempty, at most 128 UTF-8 bytes, without whitespace or control characters.
- Input and output trees preserve existing path topology and empty branches. All named outputs succeed together or an error is returned; no partial result. Existing cluster errors identify the internal definition and node.

## Example

See `tests/function_graph_contract.rs` for a full two-output sum/product graph and legacy round-trip. A function can be captured from an existing project with:

```rust
let definition = FunctionDefinition::from_cluster(
    &graph, cluster_definition_id, reference.clone(), inputs, outputs,
)?;
let bytes = definition.encode()?;
let definition = FunctionDefinition::decode(&bytes)?;
let mut library = FunctionLibrary::default();
library.register(definition)?;
let results = library.invoke(FunctionCall {
    target: reference,
    arguments: BTreeMap::from([("x".into(), Tree::single(Value::Number(4.)))]),
}, &|| false)?;
```

Import the types from `nodes::function_graph`, `nodes::model`, and `std::collections`. The caller supplies the existing cluster ID and explicitly defined bindings.

## Compatibility and limits

The tagged JSON envelope (`nodes-function-graph`, schema 1) embeds the existing validated part; it is not a .morph replacement. Decode is bounded and does not execute a graph. Source project edits do not mutate a captured function. The maximum encoded part size is inherited; the function envelope is limited to 1 MiB + 64 KiB, library to 64 definitions, and execution inherits the cluster depth, definition size, 4096 internal evaluations, cooperative cancellation, and intermediate result limits. The function boundary also validates tree topology, types and aggregate input/output weight.

`check_compatible_upgrade_from` accepts only a strictly newer minor version of the same ID and major. Old names, types and defaults are preserved (including floating point bits); added inputs must be optional. Port order/implementation may change, outputs may be added. This is interface compatibility, not proof of equivalent numerical behavior. The caller must explicitly select the new revision.

This uses the ordinary trusted cluster execution path, not a new sandbox. Existing nodes with external file access keep their current behavior; do not invoke an untrusted package merely because decoding succeeded. No I/O or execution is performed automatically by decode or registration. Evaluation still follows the entire existing root cluster in deterministic topological order; unused internal nodes are not pruned. No persistent cross-invocation result cache or direct function-call NodeKind/UI, native secondary-port binding, CLI command, or function-to-function recursion is introduced. Nested legacy cluster calls reuse existing cycle/depth checks.

## Selected branch and solver call adapters

`FunctionLibrary::invoke_if` requires one finite numeric item in exactly one branch (zero false, nonzero true). Both exact version references must exist and declare matching output names/types, independent of order. The supplied argument builder receives only the selected function reference and cancellation predicate; the unselected builder/graph is not evaluated. Errors in the chosen branch propagate, and cancellation is sticky within the call. This is a function-call API, not lazy execution of arbitrary authored wires.

`FunctionLibrary::invoke_scalar` provides the external evolutionary solver with an explicit objective callback: the selected output must be declared Number and actually return exactly one finite number in one branch. It invokes the existing atomic function path once; it does not implement candidate generation, history, mutation, ranking, or optimization. A multi-item/multi-branch result is rejected rather than flattened or averaged.

## Parallel work boundaries

- #942: legacy instance placement, recursive numeric slider defaults and version snapshots; this feature is an independent typed call interface, not another instance placement API.
- #667: bounded cluster loops; the existing single-output `run_def` signature is preserved. The small shared extraction in cluster.rs may require rebasing against its concurrent edits.
- #859: scalar expression conditions; #838: evaluator planning; #857: GHX. No changes to these systems. #1114 owns live Cluster port/error semantics; reconcile the shared extraction so only one inner traversal remains.

## Verification

`cargo fmt --all --check`, `cargo check --all-targets`, `cargo clippy --all-targets -- -D warnings`, `cargo test --test function_graph_contract`, `cargo test --test cluster_fanout` and the repository CI are required. Local Cargo/Rust and direct Git network access were unavailable during authoring; no compile/test pass or measured performance is claimed.

Follow-up: applied exact formatting diagnostics from Check run 47823784413, and authored two new regression tests for lazy selected-function execution and the scalar objective boundary. New-head CI and native graph integration remain required.

## Integration dependency
This PR is now stacked on #1114 (head `6a9f41e50d3740772f418be6fbfe9cea2e263413`, including audited main `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd`). Its previous separate `run_def_values` extraction is replaced with a small adapter over the same `run_def_all` used by live Cluster calls. Named functions retain all-or-error fail-fast behavior; live Cluster boundaries opt into error isolation. Retarget to main after #1114 is integrated; reconcile #667's loop support on the same traversal. No second executor.
