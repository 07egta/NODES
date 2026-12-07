# Shape history: non-destructive graph/geometry bridge

Refs #1062, #1050, #263, #403, #1065. This is a focused Rust-library increment, not a completed independent CAD document or viewport workflow.

## Representation and transitions

The existing v1 graph and Bake codec are the only stored data. A new frozen
Reroute node carries a complete geometry Data Tree. Its dormant `value` input
records the immediate source, while the existing evaluator returns the stored
payload without following that input. The new carrier has a distinct NodeId;
all pre-existing nodes, parameters and wires are retained.

| Operation | Result |
|---|---|
| `capture` | Freshly evaluate the live source and append a frozen carrier. |
| `fork_edit` | Decode the selected frozen geometry, run the supplied existing edit operation and append a frozen child. |
| `lineage` | Follow immediate dormant references to the live source or report the terminal state. |
| `regenerate` | Re-evaluate the live ancestor and append a new baseline; previous baselines and edits remain unchanged. |
| `detach` | Clear the dormant input only; keep the frozen payload, ID and downstream wires. |

For example, capture P into A, edit A into B, change P, then regenerate B
into C. A and B remain exactly as stored; C is the newly generated baseline.
This is not an automatic replay or merge of topology-indexed edits. The
caller can explicitly edit C again after inspecting it.

A fixed Reroute with a live parent is a baseline; a fixed Reroute with a
fixed carrier parent is a derived snapshot. Names are only display labels,
not reference identities. Ordinary Bake of another node kind is not
interpreted as a history chain. A previously baked Reroute has the same
representation and cannot be distinguished from these carriers by v1 data.

## Safety and compatibility

- The capture/regenerate command runs the existing Evaluator against the
  graph borrowed exclusively for the operation. It never consumes a stale
  viewport result. An edit callback receives the stored geometry tree,
  not a live graph or cached display mesh. Callers must resolve NodeId in
  the current document, not reuse a stale selection after Undo or opening
  another project.
- Changes are staged in a candidate graph. Existing typed connection, Bake
  codec/size limits and graph validation must succeed before committing.
  Failure/cancellation does not allocate an ID in the real graph.
- No new node kind, field, serialization codec, evaluation engine, Undo/Redo
  core, selection UI, export routing or geometry algorithm. In particular,
  a history carrier is not an Output node; existing explicit export routing
  is unchanged. The carrier is available to downstream nodes and normal
  selection/preview modes; a dedicated history panel is not implemented.
- Reference cycles and malformed dormant references are diagnosed by lineage.
  Regeneration refuses a missing, disabled, fixed or otherwise invalid
  ancestor. The existing Graph deletion API prunes dormant wires; therefore
  a detached link and a deleted parent both appear as FixedWithoutSource.
  Stored shapes survive either case. A raw missing edge is separately
  reported, and explicit detach can remove it.
- The existing Bake codec determines supported exact geometry, per-value
  and total storage limits; no approximation fallback or size-limit bypass.
  Empty and non-geometry trees are refused. The caller's edit is responsible
  for intended geometry attributes and paths. Existing v1 project size limits
  remain in force; graph-only operations do not know the whole document size.
- The existing UI's in-place unbake command remains unchanged. The new
  detach operation is deliberately different from unbake; callers should
  use detach to retain the stored geometry. These APIs do not prevent an
  explicit destructive edit via an unrelated legacy command.
- Whole graph evaluation and candidate cloning/validation run only on explicit
  commands; no performance claim or per-frame integration. A future UI should
  run expensive commands off the render thread with the existing cancellation
  and document revision checks.

## Validation and next integration

Run `cargo test --locked --test shape_history`, then the repository's full
fmt, check, strict Clippy and test gates on the exact PR head. Local Rust
tools and direct GitHub DNS are unavailable in the authoring environment,
so the added regression tests have not been executed locally.

The independent document object model, stable object/port/item identifiers,
persistent missing-vs-detached reason, command/viewport integration and
topology-aware edit replay remain separate work. Integrate with #1062 and
#1065 once their object/scene model is available; do not close either issue
on this library increment alone.
