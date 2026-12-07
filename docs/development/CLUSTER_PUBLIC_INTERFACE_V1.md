# Cluster v1 public interface audit

Baseline: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5` (main). Scope: ordinary v1 Graph/Project and .morphpart; no native multi-output model, evaluator, GHX, editor or codec changes. This is a source audit and independent executable fixture, not a claim of full Grasshopper compatibility.

## Compatibility matrix

| Contract | Current main | Independent evidence / action |
|---|---|---|
| Input identity | Ordered `ClusterDef.inputs` maps to in0..in7; no independent persistent public port ID | Authored reversed B/A order; group selection/node storage reversal |
| Public input names | Stored label retained in archive; ordinary inner node's live label comes from node name and input spec; nested Cluster uses stored fallback | Distinct Japanese stored labels versus live labels; project and part round trips |
| Public input type | Static Any, not target-specific; inner specs enforce applicable runtime input types | Move geometry required, Point accepted, static metadata remains Any; no claim of early type rejection |
| Numeric defaults | port_default derives shared numeric default from targets; instance params override it; connection takes precedence | Noncommutative arithmetic with asymmetric authored values, explicit overrides and disconnect |
| Connected grouping default | **Defect inferred from source**: group_inner copies default only when no wire; Graph::add initializes all eight generic parameters to 0, so a disconnected formerly wired scalar can become 0 rather than its authored default | Local grouping fix copies defaults independently of current connection; regression expects 31-4=27 wired and 17-4=13 after disconnect; fresh instance agrees |
| Required input | Missing numeric default needs a wire; generic slot's static 0 is not a geometry default | Move missing geometry errors, then typed Point translation gives [5,0,0] |
| Multiple targets / conflicting defaults | Existing fan-out contract, shared numeric default only if equal by bits | Existing tests/cluster_fanout.rs; not reimplemented here |
| Output identity/name/type | Single internal output NodeId; experimental declared_outputs reports legacy ID 0, Result, Any; no independent persisted name | Baseline metadata assertion; output endpoint round trip and numeric/point results |
| Public output order | Only one result in legacy v1; named multi-output and stable IDs not yet represented there | #1114/#1121; not claimed or implemented here |
| Invalid public endpoints | Missing target key/output and oversized label rejected | Invalid part fixtures assert no import mutation |
| Nested declared slot and default semantics | Separate outstanding work; do not claim equivalence | #1229 and #942; not modified |
| Rename/reorder with stable wire identity | v1 ordinal input keys; do not treat changing order on a live wired definition as a safe edit | Explicitly unverified; #1168 / #1114 coordination |

## Reference comparison

McNeel documents distinct [Cluster input/output hooks](https://developer.rhino3d.com/api/gh1/namespace/grasshopper.kernel.special/) and [GH_Cluster](https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.special.gh-cluster/) as a variable-parameter component. CreateFromDocument derives parameters from hooks; UpdateDocument maintains input/output parameters when possible. The [GH_ComponentParamServer](https://developer.rhino3d.com/api/grasshopper/html/T_Grasshopper_Kernel_GH_ComponentParamServer.htm) supports indexed input/output registration and ordering. These establish separate boundary parameters, not an oracle for default values, name precedence, or exact ordering of Cluster hooks. No Rhino/GH runtime fixture was executed.

NODES source references (pinned baseline): [cluster.rs](https://github.com/07egta/NODES/blob/1daf5712ac431d53aad5bdc8fa8db1e64cde10f5/src/cluster.rs) (33–103, 337–403, 481–621, 784–959, 973–1068), [model.rs](https://github.com/07egta/NODES/blob/1daf5712ac431d53aad5bdc8fa8db1e64cde10f5/src/model.rs) (82–101, 1952–1964, 2321–2334, 2711–2750), [multi_port.rs](https://github.com/07egta/NODES/blob/1daf5712ac431d53aad5bdc8fa8db1e64cde10f5/src/multi_port.rs) (54–82).

## Coordination

Reviewed open #942 (reusable named/default contract), #1114 (multi-output boundary), #1121 (typed function graphs), #1168 (nested canvas), #1229 (undeclared slots), #667 (loop). Inspected the src/cluster.rs hunks of #1114, #1121, #1229, #667: none modifies the grouping rewire/default-copy block. They may still require reconciliation when merging adjacent work. Do not close #1047 or #260. No dependency on these drafts.

## Reproduction

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --test cluster_public_interface_v1
cargo test --all-targets --locked
```

The six Rust tests use ordinary public APIs; the wired-default regression is expected to fail on unpatched baseline (source reasoning, not observed execution). Other cases characterize existing v1 behavior, not future port-aware behavior. Update the legacy metadata assertions explicitly when the v1 compatibility boundary migrates. No local Rust toolchain or direct Git network in authoring environment; fmt/check/Clippy/test not executed locally. GitHub Actions Check verifies its actual checkout (PR merge SHA can differ from head SHA); record the run's head SHA and actual checkout evidence before claiming a pass. Pending, skipped, cancelled, absent, or stale checks are not pass.
