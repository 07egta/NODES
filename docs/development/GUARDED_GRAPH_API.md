# Guarded Graph API (Rust host boundary)

Refs #1029, #1033, #1034, #1036; partial implementation. Based on b6adb9e7688104acc1971ac87c617ca8b9fc0699.

## Why a separate guard

The existing graph_api::apply is atomic and validates node/port types, parameter ranges, aliases, cycles, and the capability allowlist. It does not own user edit scopes, approval freshness, or downstream permission. PRs #809/#943 own MCP transport, and #945 owns natural-language planning. This module is a reusable lower-level host boundary, not another MCP server or LLM planner. Existing v1 requests and the existing CLI continue to work unchanged.

## Contract

1. The trusted host authorizes reading separately from evaluation and editing. It identifies a document instance and a monotonically increasing revision with Stamp; it owns the current Policy. Do not deserialize that policy from the model.
2. Use graph_api::catalog for permitted node kinds and input defaults/ranges/access, and guarded::inspect for bounded, ID-sorted graph pages. Explicitly opt into evaluation; otherwise no code is evaluated. Results include actual input source/type, downstream IDs, output type, status, bounded error text and aggregate item/mesh/B-rep/curve display counts. Native v1 only has one output per node; multiple ports are not invented.
3. Parse bounded untrusted JSON with graph_api::parse_request, then guarded::prepare on the current graph with the trusted stamp and policy. The default scope is empty, new nodes are disallowed, and deletion/disconnect/replace are independently disallowed. The allowed existing set covers direct writes AND affected downstream nodes. Reading an existing source outside this set is permitted. Fixed nodes cannot be edited and deletion cannot implicitly alter groups or stored fixed wires.
4. Display the native project_diff report and aliases from PreparedEdit. Keep the object in trusted host memory; never treat a model-provided serialized candidate as approval. Preparation only changes a detached candidate. By default its full evaluation must complete without enabled-node errors; a host may expressly choose structural-only preparation. A successful evaluation is not certification of geometric validity.
5. On approval, lock the same session, supply the CURRENT stamp and policy, and consume PreparedEdit::commit. Both the stamp and policy must match; an exact, bounded serialized graph comparison also detects missed revision updates, including signed zero. A stale, cancelled or failed operation does not assign the graph. The host advances revision and integrates existing history under its lock. Drop the object on rejection. The cancellation check just before assignment is the commit linearization point; later cancellation cannot undo a successful commit.

## Bounds and limitations

- Maximum 512 nodes, 128 edits, 8 MiB serialized graph snapshots, 32 nodes per inspection page. Limits are deliberately conservative for a local AI boundary. Inspection may evaluate the entire graph, not merely the page. A host must impose a request deadline and control concurrent work/retained previews. Cancellation is cooperative, not a forced timeout or OS sandbox.
- Inspection IDs and stamp components are decimal strings; the native Rust diff uses u64 NodeId. MCP adapters must encode those IDs losslessly as strings, including nested wire references. Counts are not bounding boxes, exact surface area/volume, topology certification or geometry selection handles. Errors are bounded but remain untrusted display data.
- No arbitrary paths, file I/O, script execution, capability expansion, UI click emulation, transport change, undo/redo changes or provider credentials. This builds on the existing graph_api capability and evaluator budgets, not a proof of process isolation. Unsupported graphs are rejected.
- Session identity/locking, authorization UI, audit storage, revision advancement, wire-output schemas, multi-output migration and actual MCP client interoperability remain host integration work. No existing MCP PR is modified. No native persistence format change.

## Verification

New integration regression cases cover preview/commit, default deny, transitive scope, destructive edits, group references, stale stamps/permissions/signed zero, invalid types/cycles/aliases/parameters/kinds, cancellation, evaluation errors, pagination and large IDs. Run:

```sh
cargo fmt --all -- --check
cargo check --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --test guarded_graph_api
cargo test --locked --all-targets
```

Authoring environment has no Rust toolchain and direct Git clone DNS fails. Tests are authored but not locally run. Verify exact head in Linux/Windows CI before merge. No Rhino/Grasshopper superiority, runtime or MCP conformance claim.
