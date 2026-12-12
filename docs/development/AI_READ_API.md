# AI read-only inspection API (#1034, #1037)

## Integration boundary

The transport-independent `nodes::ai_read` module borrows an already evaluated,
authorized document. It never opens a file, executes a node, edits a graph,
allocates a persistent ID, or changes the evaluator, kernel or MCP transport.
The host must supply a graph, output and optional diagnostics from the same
revision. Use `Snapshot::legacy` with `Graph` and `Evaluation`, or
`Snapshot::ports` with the existing experimental `PortProject` and
`PortEvaluation`. Do not synthesize secondary output values in legacy mode.
Use `with_diagnostics` only with the corresponding legacy diagnostic report.

The host chooses a non-reused, opaque session identifier (1–64 ASCII letters,
digits, dots, underscores or hyphens), and monotonically advances the revision
on any observable change, including evaluation completion, output changes,
selection and diagnostics. A new document/session must get a new identifier.
The module validates supplied revisions but cannot allocate or enforce revisions
across host restarts; this belongs to the session layer. Keep the immutable old
snapshot alive for delta reads; if unavailable, request a new overview/page.
Do not treat a previous shape address as a persistent B-rep face ID.

The transport must authenticate and authorize the session, constrain request
size and concurrency, enforce an overall deadline and account for its own JSON
envelope overhead. The library provides bounded compact JSON responses, not a
security policy, persistent snapshot store, background evaluation, or MCP tool.

## Progressive reads

| API | Returned information |
| --- | --- |
| overview | revision, units, counts, selected counts, cancelled state, graph-level error |
| catalog | search by existing labels/category/keywords; declared ports and safe-graph flag |
| nodes | ID, kind, bounded name, category, selected status, evaluation status, connection counts |
| node_detail / parameters | selected node metadata and paginated numeric parameters, without script or baked payload |
| connections | all connections or incident connections, source endpoint and destination input |
| outputs | declared and actually available output endpoints; missing, disabled, failed or available |
| branches / items | exact branch paths, empty branches, item counts and typed item references |
| selected_items | explicitly selected items; node selection uses the nodes filter |
| shape | one addressed item, bounds and lightweight topology counts; opt-in measurements |
| topology / topology_filtered | paged face/edge/vertex indices, bounded incidence or existing geometric samples; optional metadata predicates |
| errors | bounded original evaluation messages and optional legacy root/blocked classification |
| delta | added, removed and changed node IDs, with separate definition, connection, output, selection and diagnostic flags |

A typical client reads overview, searches nodes, inspects just the relevant
connections and output endpoints, chooses a branch and item, and requests a
single shape detail. Request measurements only if needed. Numeric parameters
are on demand; no vertex arrays, triangle arrays, scripts, baked payloads or
native body payloads are exposed by these reads. Catalog detail/operation
contracts remain owned by the existing Graph API and its separate work.

Example page request JSON:

    {"revision":{"session":"project-7","sequence":"12"},"offset":0,"limit":64,"max_bytes":65536}

Node identifiers and revision sequences serialize as canonical decimal strings
to avoid JavaScript's integer precision limit. An item address consists of
node ID, stable existing port ID, Data Tree path and original item index.
A ShapeRef binds that address to the exact session and revision. A node
selection and an item selection are separate; nodes containing selected items
also appear in the selected-node filter. No geometry selection is inferred
from the preview flag. Selection comes from the authorized host.

Each page contains the revision, items, next_offset and truncated flag.
Use the same revision, endpoint, filter and ordering when continuing.
Offsets are not signed cursors and are relative to that query. Limit 1–256;
compact JSON page budget 1,024–65,536 bytes, including the page envelope.
The host must not enlarge the payload by pretty-printing or by duplicating it
in transport fields without accounting for that overhead. A row that cannot
fit by itself returns ResponseLimit rather than skipping data. Names/errors
are bounded to 512 UTF-8 bytes and explicitly mark truncation. Path and item
indices refer to original data even when filtering; missing branches are errors,
while a present empty branch is a successful empty page.

## Geometry semantics

NODES model geometry uses millimeters; area and volume use mm² and mm³.
Scalar numeric values and point tuples also represent non-geometric values in
the current model: the geometry-unit labels are not a claim that every
Number/Point has physical length units. Unknown is never a numeric zero.

- Exact means exact for the available representation or existing analytic
  formula, not a certified floating-point error bound. Legacy axis-aligned
  solids use existing analytic area/volume and box topology. Point and
  polyline bounds are exact for the stored coordinates.
- Curves with exact geometry, surfaces, native B-reps and control cages use
  display-sampled bounds (approximate, not conservative enclosing bounds).
  Mesh bounds use the represented vertices. Surface area uses the existing
  analytic or NURBS integration API, with NURBS marked approximate.
- B-rep mass properties use the existing kernel measurement API, labeled
  approximate because mixed analytic/tessellation provenance is not exposed
  by that API. Raw topology counts and closure state are distinct from geometric
  validity. Open bodies have no material volume or volume centroid.
- For mesh details the existing export topology checker and geometry mesh
  measurement are used. Welding and signed volume are not certification of
  self-intersection, nesting or material volume. The reported vertex count
  refers to source vertices; the topology checker welds positions. Area is
  exact for the triangle representation, subject to floating-point arithmetic.
  The optional centroid requires indexed closed mass properties. A lightweight
  mesh detail does not build the topology checker or copy geometry arrays;
  an explicit detailed measurement may allocate a bounded mesh adapter.
- Face/edge/vertex indices are local to the shape/revision and named source.
  Native B-rep rows use the existing kernel's face/edge sampling at 0.01 mm;
  native indices are not asserted to match GUI pick IDs. Mesh rows use source
  triangle order and the existing sorted edge map; incidence and vertex lists
  are capped at 16 with total counts. Legacy solid and cage use their existing
  topology. Native B-rep edge and face APIs may internally build an entire
  tessellation; only compact rows are serialized. Surface and G-code topology
  queries explicitly return UnsupportedTopology.
- Vertex queries return one exact stored position per source index through the
  existing mesh, legacy box, cage or native B-rep APIs. Duplicate mesh positions
  are not welded; native vertices use unique native identity and first-encounter
  order, not the display tessellation. The native adapter is capped at the model
  vertex limit and may materialize those vertices internally. It reports failure
  rather than silently truncating the native topology. Vertex area/length are
  unknown, so measurement predicates do not match vertex rows. The center
  predicate tests the actual position.
- Persistent topology naming (#1052, Draft #1155) is not on main. This module
  does not invent durable IDs or cast native indices to them. Integration must
  use the separately reviewed persistent naming API once available, retaining
  session/revision validation and explicit ambiguity/deletion handling.

Use `topology_filtered` for inclusive index bounds (`min_index`, `max_index`),
face area or edge length bounds (`min_measure`, `max_measure`) and reported
center bounds (`center_bounds`: two xyz corners). Filtered offsets count
matching rows, while indices remain those of the original revision. Unknown
area, length or center cannot match a predicate on that value. A center
filter is not an intersection or containment query; approximate samples
retain their quality label. Inverted or nonfinite bounds and negative
measurements return InvalidQuery. Use the same predicates for continuation.

Expensive explicit measurement/topology reads use existing synchronous
algorithms; cooperative cancellation is checked before/after calls and passed
through where available. Hard real-time interruption, certified mass/box
accuracy, generic native topology search by spatial region and GUI persistent
face IDs are not supplied. The host must apply appropriate resource policy.

## Differential synchronization

Compare two snapshots from the same session with a strictly increasing
sequence. Node order is deterministic by existing ID. The result reports
additions/removals and changed definitions, incident connections, output and
selection. Errors can be requested with a previous snapshot to return only
new/changed error messages or classification; resolved errors are removed
using the delta output/diagnostic flags and a fresh read of that node.
When a structural graph error starts or clears, the diagnostics flag also
invalidates affected per-port error rows even if the evaluator output itself
has not changed. Error invalidation is based on actual error outputs, not
the node's disabled/available status. Refresh overview each revision for
graph-level diagnostics and cancellation.
Geometry allocations are compared by Arc identity rather than a display
mesh hash or serializing shape data. This is conservative: recomputed equal
geometry and any baked node may appear changed. Scalars compare floating-point
bits, preserving signed zero. Cluster definition differences conservatively
flag referencing nodes. This is a snapshot diff, not a persistent event log;
it scans node metadata and branch/item references. Offset paging may rescan
earlier predicates; node and item listings separate matching from projection
so skipped rows do not all allocate response records. It is optimized for
selective reads rather than an entire large graph export. If a prior snapshot is absent, use a fresh read. A revision
change invalidates every old shape reference even if its logical address
is unchanged.

## Benchmark and correctness evidence

Run on the exact PR head:

    cargo fmt --all -- --check
    cargo check --all-targets --locked
    cargo clippy --all-targets --locked -- -D warnings
    cargo test --all-targets --locked
    cargo test --release --locked --test ai_read_api benchmark_ai_read_scaling -- --ignored --nocapture --test-threads=1

The benchmark builds 100, 1,000 and 10,000 Number nodes, evaluates with the
actual Graph API, edits the final node, and evaluates again. It measures:
(1) two full scalar graph+evaluation JSON context transfers, (2) a first
node-summary page, delta and focused changed-node/detail reads, (3) all
initial node-summary pages. It prints JSON records with bytes, approximate
tokens (ceil(bytes/4), explicitly a heuristic and not a tokenizer), calls,
elapsed milliseconds and separate snapshot-index time. Evaluation and
graph construction are outside the transfer timing. (1) and (2) cover
different information volume by design; (3) demonstrates complete node
summary coverage, not complete raw geometry equivalence. Correctness is
asserted by exact ID coverage, changed ID and numeric value, and page limits.
No absolute speed or reduction claims are made until this benchmark runs.

Additional tests cover selected and stale IDs, UTF-8 response limits, decimal
IDs above 2^53, empty and missing branches, errors, real experimental XYZ
outputs, exact box measurements, open mesh topology, connectivity,
revision-scoped deltas, structural-error visibility, disabled-node error
changes, conservative geometry identity and large mesh
listing without coordinate payloads.

## Coordination / verification

Base main: b6adb9e7688104acc1971ac87c617ca8b9fc0699. #809 and #943
implement MCP adapters, #945 implements planning. This PR does not modify
those files, the evaluator, the multi-port model, persistent ID management,
the native file format, or geometry algorithms. It adds a library surface and
tests; host adapter wiring is separate.

Local environment has no Rust toolchain and direct clone DNS is unavailable.
Compilation, rustfmt, strict Clippy, test execution, Linux/Windows CI,
measurements and live GUI/MCP integration are not verified at submission.
Do not mark these issues complete or merge until the exact candidate has
passed required checks and the benchmark results have been collected.
