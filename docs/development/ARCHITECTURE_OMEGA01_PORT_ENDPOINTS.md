# Architecture Evolution Ω01: explicit port endpoints

Base: main 220d0c30b52ae1900881662f07766599eca42dcd.

## Why a staged migration

The original Mission 11 work (#13, #14, #17) was closed without merging.
At inspection the formatted #17 head 1668e31decd0dde491adfa359816324cba518583
was 518 commits behind main and 5 ahead. Replacing current engine/model/canvas
with those files would remove later performance and geometry work. In
particular main uses parallel level scheduling, exact output revision
retention, bounded cancellation and dense/sparse topological indexing.

- `model.rs`: input key → NodeId, one output type per NodeSpec.
- `engine.rs`: one Tree/result and cache entry per node.
- `canvas.rs`: one output socket, NodeId-based wire gestures.
- `persistence.rs`: strict v1 envelope, bounded/atomic file handling.
- `graph_api.rs`: strict transactional API v1, capability restrictions.
- `cluster.rs`: one output node per definition, virtual IDs for inputs.
- `project_diff.rs`: semantic diff of legacy input maps.

## Checkpoint 1

`src/multi_port.rs` reuses the NODES-native PortRef / PortId / primary ID
contract from Mission 11. No external source code or new dependencies
are incorporated. Point-producing nodes retain their original primary
Point output (ID 0), and expose X/Y/Z projections (IDs 1/2/3). This differs
from the historical DeconstructPoint node's output numbering: do not
interpret that draft's files as this format.

An explicit tagged experimental envelope (`nodes-port-graph`, version 2)
embeds all v1 project metadata with empty top-level input maps and an
authoritative list of wires. Decoding a normal v1 project creates explicit
primary endpoints; a primary-only graph can be converted back to v1.
This is a separate library API, not a new desktop .morph file format.
Secondary endpoints cannot be downgraded silently. Unknown versions,
ambiguous duplicate wires and invalid endpoint types are rejected.
The existing desktop loader/writer and API v1 remain unchanged.

During evaluation, only connected or explicitly requested secondary
endpoints are materialized as transient PointComponent adapters; fan-out
shares an adapter. Existing parallel computation, tree matching, resource
limits, cancellation and numerical revision retention remain in use.
Returned results/timings use PortRef, not transient IDs. Adapter caches
are separate but IDs can shift when the demand set changes; this is
conservative reuse, not a native permanent per-port cache. All primary
outputs still evaluate. Safe evaluation applies the existing Graph API
capability boundary to the lowered graph. Trusted library evaluation has
the same capability exposure as the existing trusted evaluator.

## Validation

Five unit tests in the module cover legacy round-trip (including signed
zero, project metadata and repeated source), independent XYZ routing
and caching, invalid transactional rewiring/cycles, untrusted capability
rejection, and malformed/ambiguous/future format rejection.

Suggested commands:
- cargo fmt --all -- --check
- cargo test --lib multi_port::tests --locked
- cargo clippy --workspace --all-targets --locked -- -D warnings
- cargo test --workspace --locked

Local Cargo/rustfmt unavailable and GitHub DNS inaccessible in the
execution container. Tests are authored, not reported as passing.
No Windows/GUI verification. Keep draft until CI and review.

## Remaining migration gates

1. Native runtime endpoint data, ordered multi-source input lists, stable
   dynamic input/output IDs and true per-output cache/dirty revisions.
2. Native XYZ decomposition, Dispatch A/B, surface/curve and mesh outputs,
   per-output error policy and demand-specific scheduling.
3. Canvas, wire gestures, preview, clipboard, history, semantic diff and
   Graph API v2 edit transaction integration. Keep v1 behavior.
4. Multi-output Cluster interfaces and internal wiring; adapt nested
   definitions, serialization, part packages and validation.
5. Unify actual desktop persistence with strict migration, all sample
   fixtures, save/reopen and Windows interaction tests. Do not replace
   v1 desktop storage until all consumers understand endpoints.

No Grasshopper equivalence or production completion claim.
