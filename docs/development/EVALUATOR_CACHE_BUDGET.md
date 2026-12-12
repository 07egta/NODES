# Evaluator result cache: LRU and estimated byte budget

Base main: `3fcf10c7d256823d7da57dfde5fd212e77a98422`. Related: #262 and #265 (partial cache work only).
The normal desktop worker uses `Evaluator`; the change also applies to its
other callers without modifying public Value/Tree or graph persistence.

## Audit and policy

- `PROJECT_FEATHER.md` documents existing borrowed inputs (Cow), immutable Arc
  geometry and oldest-revision eviction; #254 already avoids temporary Data
  Tree copies. Do not repeat those changes. `OMEGA_WORKLOAD_PERFORMANCE.json`
  measures a historical Linux evaluator build, not current cache RSS. The
  diagnostics heap benchmark measures diagnosis, not result-cache retention.
- #934 changes remote dependency indexing, #838 demand evaluation, #885 GPU
  buffers, #910 shared preview mesh conversion. Their algorithms are excluded.
  #895/#722/#713/#686 also touch engine.rs outside this cache-policy change.
- Separate semantic revisions from access recency. A cache hit refreshes its
  LRU stamp, never the dependency revision. Use the existing ordered B-tree
  structures: lookup/recency/eviction are logarithmic, without a linear
  victim scan or a new crate.
- Preserve the original 3,000,000-unit logical output and retained-weight limits.
  Additionally enforce a configurable per-Evaluator **estimated** result-cache
  budget, initially 256 MiB. This is a proposed policy default, not a value
  derived from a 16 GiB Windows measurement. Budget 0 disables retention, not
  node execution or the original output limit.
- Account for a fixed per-entry overhead, owned parameter and input key names,
  script/cluster key data, baked JSON, error strings, tree branch containers,
  Value slots and 32 estimated bytes per logical weight unit. A large key
  is rejected before cloning it; a large result is rejected before cloning
  the result. JSON inspection is bounded to 64 levels; excessive depth
  bypasses admission rather than truncating cache identity.
- Keep exact cache key comparison, signed-zero behavior, external-input and
  cancellation rules. No hash-only identity, approximate equality, persistence
  changes, global interning, unsafe allocator or new dependency.
- Expose `set_cache_budget_bytes`, `cache_stats` and `clear_cache`. Shrinking
  a budget trims immediately. Clearing releases cache-owned references, not
  caller-owned evaluations. Capacity evictions are lifetime counters.

### Allocation alternatives

Existing Arc payloads already prevent deep copies of immutable geometry.
The retained Tree containers themselves are still cloned because Evaluation
exposes owned Tree values. Sharing the whole tree through Arc or using Cow at
that public boundary would require a separate compatibility review and
profiling; a private Arc that is immediately cloned into the public Tree
would not remove the required output clone. A global deduplication table or
custom allocator also risks retaining more memory and changing performance.
This increment retains Arc/Cow where they already exist and prevents result
copies for rejected admissions instead. It does not claim content-level
geometry deduplication or new physical-memory accounting.

The estimate deliberately charges shared payloads per reference and does not
claim to precisely bound real allocation size. In particular, it does not
measure graph storage, cluster signature storage, caller/UI snapshots,
temporary node work, renderer, GPU, allocator fragmentation, or process RSS.
A smaller cache may also increase recomputation. LRU adds two ordered-index
operations on a hit, so warm evaluation overhead must be measured.

## Independent policy model (not Rust or CAD measurements)

A separate JavaScript model compared equal-size entries with a bounded
capacity, using insertion-age (unique semantic revisions at each insertion)
versus access-age eviction. All steps checked the entry-count bound.

| Synthetic access trace | Capacity | Requests | Insertion-age hits | LRU hits |
| --- | ---: | ---: | ---: | ---: |
| 1,000 epochs alternating 8 hot IDs with 8 new IDs | 16 | 16,000 | 4,000 (25%) | 7,992 (49.95%) |
| 1,000 sequential scans of 20 IDs | 16 | 20,000 | 0 | 0 |
| 1,000 epochs of three 8-hot-ID scans then 8 new IDs | 12 | 32,000 | 16,000 (50%) | 16,000 (50%) |

This is a policy sanity check, not a measured speedup, memory saving or
hit-rate prediction for NODES. The real evaluator has weighted entries,
semantic keys, dependencies and batched processing. Scan workloads can
thrash under either policy.

## Regression and measurement procedure

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --locked --lib engine::tests
cargo test --locked --test semantic_cache_regressions
cargo test --locked --test engine_perf_tests -- --nocapture
cargo test --locked --test cache_memory_regressions
cargo test --locked --release --test cache_memory_regressions --no-run
```

The new tests cover LRU order independent of revision, key and error costs,
disabled/limited cache output parity, Arc identity and release, caller-owned
evaluation lifetime, 512 edit/delete/cancel/recovery cycles, and retained
budget invariants. The ignored `cache_budget_workload` reports cold time,
128 warm/edit samples, hits, misses, hit rate, median/p95, observed retained
estimate and evictions for 48 independent mesh nodes.

```sh
NODES_BENCH_CACHE_MIB=256 cargo test --locked --release --test cache_memory_regressions -- --ignored --exact cache_budget_workload --nocapture
NODES_BENCH_CACHE_MIB=4 cargo test --locked --release --test cache_memory_regressions -- --ignored --exact cache_budget_workload --nocapture
NODES_BENCH_CACHE_MIB=0 cargo test --locked --release --test cache_memory_regressions -- --ignored --exact cache_budget_workload --nocapture
```

Run the emitted test executable directly for process-memory sampling, not
cargo. On Windows PowerShell set `$env:NODES_BENCH_CACHE_MIB = '4'` (also
repeat with 0, 16, 256), and run the test executable with the same arguments.
Record working-set and private-bytes samples from Windows Performance
Recorder or a process profiler, with the same OS, CPU, allocator, compiler,
release profile and workload. Run at least five fresh processes per setting.
The reported peak estimate is sampled after evaluations and excludes
temporary allocations; measure process peak separately. To compare against
the old implementation, also use the unchanged `engine_perf_tests` on exact
base and candidate revisions. The existing opt-in engine comparison workflow
uses paired base/candidate timing; it is skipped for draft PRs. Do not
conflate cache-disabled candidate with historical main.

Suggested next experiment: replay a real large .morph project under a 16 GiB
Windows memory limit, varying cache budget, editing and cancelling at least
1,000 times, recording correctness, median/p95, hit rate, working set and
private bytes before edits and after cache clear/idle. Keep logical limits
and record both the OS peak and retained-cache estimate. No commercial-CAD
comparison is available.

## Actual status

The GitHub connector was used to inspect the frozen base, prior PRs, code
and historical profiling reports, and save the implementation and tests.
Local Rust/Cargo is absent and GitHub clone DNS is unavailable. Only the
independent policy model above has been executed. Rust compilation, fmt,
Clippy, regression and release workload results, exact-head CI, real
allocation counts, Windows 16 GiB behavior, RSS, long-session physical memory
and comparative timings are **not verified**. Keep the PR draft until those
checks are available. No speed or memory-reduction percentage is claimed.
