# Native ordered port graph contract (#1042)

Status: model-only migration boundary, not a replacement evaluator, editor or
file format. Based on main `b6adb9e7688104acc1971ac87c617ca8b9fc0699`; #312, #867, #855 and #876 were already
merged. The staged evaluator and tagged document are unchanged.

## API and ownership

- `Graph::into_port_graph()` consumes a validated ordinary graph and
  moves every top-level legacy connection into a `Wire` with
  `PortRef::primary(source)`. Node IDs, parameters, annotations, baked
  restoration links and cluster definitions are retained. Only the native
  ordered wire list is authoritative; the retained metadata has **no**
  top-level `Node::inputs`.
- `PortGraph::from_parts` validates raw model handoffs; mixed legacy/native
  live edges are rejected. `into_parts` returns all data, including declarations.
  `TryFrom<&PortProject>` imports a graph snapshot using the same existing
  Wire, PortRef and PortId types; unsupported envelope identities and excessive
  wire counts are rejected before cloning. This is native graph validation,
  not tagged adapter lowering or project-level validation; document-level
  metadata stays with its owner.
- `add_node` uses the ordinary allocator and defaults. `remove_nodes` removes
  the selected node IDs, their incident native wires and extra declarations,
  and prunes legacy group membership and baked restoration references. Unknown
  IDs are rejected, IDs are never recycled, and a rejected deletion changes
  nothing. `set_remote_channel` reuses the legacy name rules, then validates
  the native graph (including fan-in). These operations validate a complete
  candidate snapshot before publication; they are not incremental edit paths.
- `PortId` is a u32 scoped to a node, not a position or label. Existing
  primary=0, XYZ=1/2/3 and Dispatch A/B=1/2 stay unchanged. Native callers
  can append extra typed `OutputPort` declarations (up to 65,536 in total)
  with sparse IDs, without changing existing declarations. IDs cannot collide
  with built-ins or each other. This declares shape only, not a new kernel.
- Input identity is the existing canonical string key scoped to the target node.
  New API edits accept existing aliases; raw wires must contain canonical keys.
  Compatibility is exactly `DataType::accepts` (including Any and geometry
  categories), not an assertion about runtime values.
- `connect` appends; same source endpoint and same target input is an error.
  Different output endpoints from one node may feed the same input; the same
  endpoint may feed different inputs or nodes. `incoming` returns authored order;
  `outgoing` and `output_type` expose read-only downstream and declared types.
  For bulk consumers, `connection_index()` builds a borrowed snapshot with
  indexed node lookup, canonical input lookup and downstream wire slices. It
  preserves per-input order and exact endpoint identity, has storage
  proportional to the authored node/wire counts, and cannot be used across a
  mutable graph edit. It is derived from the single authoritative wire list,
  not a second editable graph.
- `replace_inputs` compares the entire previous sequence before atomic replace,
  reorder, or clear. `disconnect` removes one exact endpoint, with absence as
  a no-op. `reconnect` replaces one exact old endpoint in place; missing old
  endpoint is an error. Failed validation leaves every existing wire unchanged.
  The relative global positions of wires for different inputs are not semantic.
- `replace_inputs_batch(&[InputReplacement { to, input, expected, next }, ...])`
  compares all input sequences against the same pre-edit snapshot. It rejects
  repeated canonical input identities (including aliases) and caps the number
  of edits at 65,536. It validates only the complete candidate, so atomic
  edge reversals can succeed even when an intermediate edit would form a
  cycle. Stale, invalid, over-limit or cyclic transactions leave every wire
  unchanged. Unchanged wires retain their relative order; previously empty
  input sequences append in request order. Target IDs are indexed once for
  the batch instead of repeatedly scanning all nodes. No evaluator or codec
  is invoked.
- Every edit validates endpoint declaration, type, duplicate policy, baked
  restrictions, total wire count (65,536), and node-level cycles, including
  hidden remote dependencies. Kahn traversal uses compact maps keyed by actual
  authored IDs and never allocates according to the largest ID. Named receiver
  edges are represented through the unique active sender to avoid expanding
  fan-in times receiver count; duplicate/blank names remain diagnostics.
  Dependency order is conservative at node granularity, not an output-specific
  execution plan.
- `to_legacy` refuses secondary edges, multi-source inputs, or additional
  declarations (even unused). It never materializes adapters, truncates inputs,
  or silently drops declarations. Primary-only single-input graphs restore
  their original node metadata and live inputs.

## Handoff / non-goals

Ordinary `Graph`, legacy UI and existing tagged projects keep their existing
public behavior. Native connections are opt-in through this API; the legacy
evaluation engine must not evaluate the metadata graph as though its empty
inputs were the user's real graph. The model does not implement Serialize.
Evaluator, canvas, project codec, nested cluster interfaces, baked restore
migration and output-specific dependency policies are separate follow-ups.
A future native document should own this model and its metadata, not keep a
parallel editable legacy graph. No existing output kernels are added here.

## Verification

`cargo fmt --all -- --check`, `cargo check --all-targets --locked`,
`cargo clippy --all-targets --locked -- -D warnings`,
`cargo test --all-targets --locked`.

Focused: `cargo test --locked --test native_port_graph`.
Local Rust binaries and direct Git network were unavailable during authoring;
CI is required. The earlier follow-up merges pinned main `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd` and adds four batch-edit regression cases. The next follow-up applies the exact reported formatting corrections from Check run 47837177198 and adds two model lifecycle/remote-cycle tests. All require exact-head CI. Keep #1042 open until integration and verification are complete.

## Parallel coordination

#746 touches the same parent module on an older base; reconcile its actual
remaining changes before integration rather than reverting the current main.
#1118 (codec), #1115 (canvas), #1119 (standard outputs) and #1114 (clusters)
are separate integration boundaries. No changes to their files are included.

The follow-up graph-only migration guard and borrowed connection index add
three focused tests: rejection of foreign envelope identity, wire limit
rejection, and exact indexed fan-in/outgoing order with sparse node IDs and
canonical aliases. They require exact-head compilation and CI verification.

## Public typed port handoff and dynamic declarations

- `input_spec(node, key)` returns the ordinary static InputSpec including
  its canonical key and declared type; use (NodeId, key) as the receiving
  endpoint. Aliases resolve to that same identity. Existing Wire fields and
  OutputPort/PortId are unchanged.
- `PortTrees = BTreeMap<PortRef, Tree>` is a model-only successful-payload
  handoff, not an evaluation cache. Each endpoint has an independent tree
  with its original path keys, sparse and empty branches, item order and
  values. A missing endpoint is not a present empty tree. No implicit
  projection, merge, fallback or flattening occurs.
- `validate_output_tree` checks the declared output exists and each item
  satisfies the existing DataType::accepts rule; `validate_output_trees`
  accepts a partial map and validates each present endpoint. An unknown
  output is rejected even if its tree is empty. Declared types alone are
  not a promise of kernel support or baked-port connectability. Runtime
  errors, finite values, resource limits, revisions and cancellation remain
  the evaluator's responsibility (#1130).
- `replace_extra_outputs(node, expected, next)` atomically compares the
  complete old extra-output sequence and replaces its display order. It
  permits new sparse IDs and static label changes, but existing ID/type
  pairs must remain unchanged; built-in declarations cannot be overridden.
  Wires remain exact and ordered. Stale schemas, duplicate IDs, exceeded
  limits and changes to existing types are rejected without mutation.
- Removal (even of unwired extras) is deliberately rejected until durable
  retired-ID ownership is agreed with codec and dynamic-node owners. This
  avoids recycled IDs giving stale references a different meaning. Input
  declarations remain the existing static NodeSpec keys; variable cluster
  and script inputs and runtime-owned labels are not implemented in this
  model increment. Deleting the owning node still removes its declarations
  and incident edges via the existing lifecycle operation.
- Two additional regression tests exercise independent per-port sparse/empty
  trees, wrong and unknown output types, canonical input metadata, schema
  growth/reordering, stale/type/removal/duplicate rollback and exact wires.
  These tests require CI on the new head; prior-head success is not evidence
  for this change.
