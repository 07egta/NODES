# Bounded scratch and borrowed trees (#1360, #1361, #1383)

Baseline: `29305e2b9b9015ac1143966cab004438eed03623`.
This is a **partial implementation**, not an issue closure.

## Scope and ownership

- #1187 owns numeric-list scans/blur scratch; #804 owns nearest-neighbor scratch;
  #990 owns triangle BVH scratch; #1186 owns mixed-radix item matching; #1189
  owns transform-path scratch and Dispatch capacity. Their inspected changes are
  unmerged. #972 owns Builder/path validation and #829 owns ordinal matching
  internals. The small Merge/Entwine iterator adapter touches #1189's neighboring
  hunk; reconcile before integration. #1130 owns native multi-port evaluation.
- Whole-tree adapters now read existing Cow input storage without a clone, with
  the original public slice API and identical validation. Only destination
  values/paths are materialized. Arc-backed payloads remain shared. Tree
  statistics no longer builds a temporary statistics vector.
- Legacy branch matching streams each alignment; item-argument scratch is
  invocation-local, at most 64 references in logical length. Unique result
  paths move into the map after success. No references survive the evaluation.
- Polygon triangulation uses a per-thread idle scratch pool for local coordinates,
  projected coordinates and ring indices. Capacity grows in bounded power-of-two
  classes. At most 64 KiB of Vec capacity is retained **per thread** between
  successful operations; output faces remain independently owned. Cancellation,
  validation error, panic and thread exit drop active buffers. Reentrant callbacks
  do not hold a RefCell borrow. Idle callers can explicitly release the pool
  with release_thread_scratch; no process-wide memory-pressure listener is added.
  Active work can exceed the idle cap, within the existing 2048-vertex limit.
  The pool does not promise secure erasure of freed backing memory.
- Do not introduce a general bump allocator or change the runtime Tree layout
  before profiling demonstrates a need. The compression experiment owns a Vec
  or exact constant / consecutive-i32 run. It preserves every f64 bit,
  including signed zero; dense fallback moves its Vec without a copy. Only
  finite bit-identical constants and exact unit sequences compress; NaN and
  nonnumeric values stay dense. This is a test prototype, **not a deployed Tree
  representation**. No path interning, shared immutable branch ownership or
  general numeric series support is claimed. Current Value has no Null variant;
  existing empty branch behavior and codec are preserved; no GH runtime oracle.

## Evidence protocol

The existing Check workflow covers format, Clippy, and all-target tests.
The separate read-only PR workflow checks out the exact pinned baseline and
exact candidate head on Windows/Linux (no ready-for-review requirement), runs
focused tests and compiles the same copied fixture on each checkout. It alternates
9 paired samples after an excluded pair. Each sample validates literal paths,
values, empty branches and polygon triangles; a mismatch fails the workload.
The graph workloads measure four edits after an excluded initial evaluation;
the polygon workload measures alternating 4/32-vertex triangulations.

The benchmark-only GlobalAlloc forwarding wrapper counts successful allocation
and reallocation calls and peak live requested heap bytes. It cannot measure
allocator bookkeeping, OS memory, mmap, transient internal realloc overlap or
GPU allocation. It introduces the minimum unsafe required for the instrumentation
only (not production); explicitly review the forwarding contract. Its bookkeeping
and correctness checks affect timings on both sides. Separate process peak RSS
(Linux time) or peak working set (Windows API polling, null if not observed)
includes startup/fixture preparation. Heap counts are process-wide, not RSS.
No ratio is accepted before same-host evidence and independent correctness.

Run:
```sh
cargo test --locked --test bounded_scratch_contracts --test compact_branch_experiment
cargo test --locked --lib polygon_triangulation::tests
cargo run --release --locked --example bounded_scratch_benchmark -- sparse
```

Unverified: authoring runtime lacked Rust/Cargo and direct GitHub git transport.
No compiled test, real timing, memory savings, Windows hardware result, GH
compatibility, or full resolution is asserted. Read the exact-head Actions
receipts and review concurrent PRs before integration. Leave the PR draft and
all issues open.
