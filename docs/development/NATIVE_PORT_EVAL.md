# Native endpoint evaluator — #1043

## Integration boundary

This independent change introduces `nodes::engine::port_eval` using the existing
`multi_port::{PortRef, PortId}` and `model::{DataType, Tree}` types. It does not
change the authoritative graph or wire format, the legacy Evaluator, the tagged
PortEvaluator, the editor, persistence, individual geometry kernels, or
dependencies. The one-line engine module export is the sole edit to an existing
Rust source file. The existing transient bridge (#312/#867) remains intact.

The owner of #1042 supplies the read-only Plan, including stable node/port IDs,
declared types, ordered bindings, disabled state and evaluation-local revision.
The plan is an ephemeral projection, not a second serialized graph. A revision
must change whenever a node's evaluation-affecting local state changes; it must
not be reused for different state in a cache namespace. Switch documents or
kernel implementations by clearing the evaluator. Changes to bindings (including
their order), expected types, disabled state and upstream endpoint revisions
are also checked explicitly. The canonical model owns fan-in validation and
rejection of node cycles. Hidden dependencies (e.g. remote send/receive) must
be supplied by the future graph adapter, and clusters, safe/untrusted execution
and native thread-affine kernels must keep their existing policy boundaries.

## Evaluation semantics

- Explicit requested ports select the reachable subgraph. An empty request
  executes nothing. Demand traversal is iterative, uses typed endpoints, and
  groups the reachable node DAG into deterministic levels.
- Each node is called at most once in one successful evaluation, with the
  union of its uncached executable requested ports; the kernel returns
  independent typed trees or port errors. A request can contain ordered
  fan-in bindings sharing an input name. A failed upstream endpoint suppresses
  only the ports that depend on it. Disabled nodes emit empty trees without
  visiting their dependencies.
- Cache keys and revisions are per endpoint. Unchanged results preserve
  their prior revisions, using the existing exact signed-zero-sensitive
  comparison and conservative immutable geometry pointer comparison.
  A node invalidation drops its entries; downstream entries are checked
  against the newly produced revisions on demand. Demand changes alone do
  not evict non-demanded entries when they fit.
- Cancellation is cooperative, latched across threads and checked before
  transactional publication. A cancelled run returns no partial outputs
  and commits no cache entries. Graph/contract/budget failures likewise do
  not publish. A blocking kernel cannot be forcibly interrupted.
- Worker dispatch is bounded, deterministic on publication, and explicitly
  opt-in per node; unknown/thread-affine kernels stay on the caller thread.
  The cache and aggregate published output have conservative logical weight
  limits; these are not exact heap/RSS limits. Batch intermediates and
  kernel-internal allocations remain subject to their kernel limits.
  This is not a replacement for the separate LRU/scheduling work.

## Existing bridge test adapter

The test-only adapter reads an actual tagged PortProject (no new graph format).
It uses existing node_inputs/evaluate_node APIs for Number, Point, Reroute and
legacy Dispatch primary. It evaluates the Point kernel once for multiple XYZ
projections and partitions named Dispatch A/B in one pass after existing input
validation/transforms and branch matching. The legacy primary selector can
have distinct branch matching or an error, and is intentionally evaluated as
a separate compatibility view inside the same node invocation. This test
adapter is not the production kernel registry, and is not a claim that all
components, clusters, remote dependencies or the desktop now use native ports.

## Verification

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
cargo test --locked --lib engine::port_eval::tests::ten_thousand_nodes_cold_warm_and_incremental_measurement -- --nocapture --test-threads=1
```

The tests cover actual XYZ/Dispatch A/B downstream routing with sparse paths
and primary-side errors, ordered fan-in, cache reuse across demand changes,
exact signed zero, error isolation and recovery, disable/re-enable, invalidation,
one-shot cancellation with transactional cache rollback, invalid endpoints,
type rejection and cycles. The 10,000-node test has 5,000 two-output producers
and 5,000 consumers (15,000 demanded endpoints). It checks every consumer's
value for one and four worker configurations, cold/warm/single-edit kernel
counts (10,000/0/2 respectively), and emits wall-clock timings to CI stderr.
These are assertions and a measurement harness, not measured results until
executed. No speedup claim or full #1043 closure is made before exact-SHA
CI and the canonical #1042 integration are verified.

## Coordination

Base at authoring: b6adb9e7688104acc1971ac87c617ca8b9fc0699.
Merged #312, #867 and #855 were audited; #838 (demand_eval), #934 (legacy
engine dependency indexing) and #937 (legacy cache policy) are independent.
The new module deliberately does not modify their evaluator implementations.

## Follow-up: cache validity and measurements

- Align with #1117: input binding order is authored order; distinct source
  endpoints can share an input. The test fixture no longer uses a duplicate
  connection forbidden by the canonical graph. Additional output IDs are
  stable declarations, not evidence of implemented kernels.
- Match the legacy evaluator's deadline policy: TIMEOUT_ERROR and every
  transitively affected endpoint are excluded from the retained cache.
  Deterministic independent errors are still cacheable. A successful sibling
  remains valid; explicit single-port invalidation is available.
- Check cancellation inside binding traversal and during cache retention.
  Keep the previous cache intact until the final cancellation checkpoint;
  worker creation failures return a transactional error after joining started
  workers, rather than panicking from scope.spawn.
- The 10k fixture now reports logical cache weight and Linux process-wide
  VmHWM (KiB, before/after; None where unavailable). Run the focused test in an
  isolated process for memory interpretation. VmHWM is cumulative, not a
  per-evaluation allocation count; no speedup or RSS measurement is claimed
  until observed. The actual tagged 10k-node reference remains #1165.
- Native production graph and grouped kernel integration are still separate:
  #1117 and #1119 remain unmerged, hidden dependency projection and real
  canonical graph adaptation must be verified before closing #1043.

### Actual authored reference (native path)

The native test-only adapter now indexes incoming wires and node references
once. The additional actual fixture mirrors #1165's 2000 Point + 8000 Add
topology, demanding primary Point, X/Z and Add endpoints (14,000 results).
Independent scalar and full Tree assertions cover every endpoint, cold/warm
and one X edit, with 1 and 4 worker caps. Expected native kernel invocations
are 10000/0/3, and computed port counts 14000/0/5; unlike the legacy reference,
no transient XYZ nodes are scheduled. The adapter uses existing Point/Add
kernels; only those pure kernels opt into parallel dispatch. It is a tagged
test adapter, not canonical production integration.

The native test reports time for two plan snapshots separately from evaluation;
the legacy test includes lowering in its time, so do not compare those timings
as equivalent end-to-end measurements. Process HWM includes fixture and test
harness allocations. Run individually in release mode for meaningful results:

```sh
cargo test --release --locked --lib engine::port_eval::tests::ten_thousand_authored_nodes_native_point_add_reference -- --nocapture --test-threads=1
```

A final-checkpoint cancellation test compares the old keys, revisions and
values after cancellation, including retained non-demanded sibling ports.

## Follow-up: allocation-free cache-key hit comparison

The retained key is shared immutably with `Arc<Key>`. Before building a
replacement key, a warm evaluation compares the existing ordered bindings,
types, disabled state, local revision, and upstream endpoint revisions by
reference. A hit does not allocate or copy its binding vector and names; the
entry is shared across cache retention and the next transactional state.
A mismatch builds the ordinary key and executes only the invalidated demand.
The transient-error policy and final cancellation commit point remain unchanged.
This reduces key allocations, not all allocations: demand scheduling and
result maps are still rebuilt, and performance improvement requires measurement.

Two added tests check actual key identity across narrow/widened demand and
order edits, and independently isolate wrong runtime types from an Any output
and a mismatched declared typed output, including recovery. No graph model,
UI, individual kernel, compiler, legacy evaluator, or dependency changes.

## Grouped result routing contract (#1043)

The evaluator's strict `Kernel::run` callback still returns exactly the
executable requested ports. For grouped component kernels (including the
staged #1119 API), `route_grouped_results` adapts one full calculation into
that demand-only map using stable PortId keys, never positional indices.
An adapter can map each `(OutputPort, Tree)` from a successful grouped solve
to `(port.id, Ok(tree))`; an atomic solve failure must explicitly return an
error for every affected requested lane. Only group requests with compatible
resolved inputs. Independent primary selector views may need separate work.

Undemanded grouped lanes, including errors, are not published or cached.
Missing/duplicate requested lanes become explicit independent errors, and
the normal evaluator still validates the returned types and Tree topology.
Raw Kernel callbacks that do not use this adapter retain their strict
missing/extra-result contract. A group may incidentally compute unused lanes;
this is not a claim that every node kernel supports per-lane lazy computation.

The independent contract fixture uses nonconsecutive IDs, mixed Number and
Point trees with distinct sparse/empty branches, duplicate root demands,
one consumer with two independent output dependencies, and a second consumer
sharing the exact immutable upstream Arc. It covers explicit, missing and
duplicate lane errors with valid sibling outputs, and cold narrow demand.
No cache policy, graph model, codec, UI, or component math changes. #1117
and #1119 remain staged; their production integration is not claimed.
