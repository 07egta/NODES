# GPU resident data admission (#163, #164, #171)

Base main: `b6adb9e7688104acc1971ac87c617ca8b9fc0699`.

## Scope

The existing `compute_policy::choose` compares exact workload signatures and requires a five-sample, 20% end-to-end wall-time margin for Auto. PR #885 independently owns the vector wgpu adapter, reusable scratch buffer allocation, explicit warm calibration and benchmark. This task does not edit those files or duplicate that work. Historical #175 and #422 implement reference/fallback and adapter receipts; #132 is the earlier compiler coordination note. #777 is the dependency upgrade; no dependencies change.

Provide a worker-owned, kernel-neutral admission/cache API for **actual owned handles** to completed resident allocations. The cache must distinguish device generation, graph revision, producer, input and kernel revisions, output and data format. Admission must account for live pinned allocations and external/transient bytes; eviction must never remove a still-in-flight handle. Explicit completion after fence/readback releases a pin; a revision change invalidates old results without freeing pinned allocations prematurely. Route decisions reuse the existing policy; caller supplies real measured profiles and actual adapter limits. No new GPU kernel, renderer, graph evaluator, or benchmark.

Conservative default: 16 MiB logical resident budget, configurable; not an Intel Arc VRAM measurement. Explicit graph revision changes invalidate the whole cache to avoid stale re-publication; no fine-grained cross-revision reuse yet. The existing GL-only wgpu path is not changed. GPU chaining and production integration require backend/graph ownership and are not claimed by this API alone.

## Implemented

- `ResidentCache<T>` owns the actual allocation handles (T can be a wgpu Buffer or a backend-owned buffer set); at most 256 entries. Idle-only LRU eviction and explicit pins track submitted work until completion. Allocation closures run only after checked admission; duplicate/stale keys and arithmetic overflow fail closed.
- Budget is caller-configured; `DEFAULT_RESIDENT_BUDGET` is 16 MiB. `set_budget` can reduce it on pressure without dropping in-flight allocations. `release_idle` frees idle handles. Logical bytes do not measure OS/shared GPU memory or driver-retained allocations.
- `EpochProfile` ties the existing measured profile to a graph/device epoch. `route` is pure; `prepare_route` additionally evicts only when a GPU route wins. The existing policy retains CPU-only, exact CAD, empty, unavailable, resource, unmeasured, and not-faster decisions. Explicit GPU cannot override precision or capacity checks. Use actual adapter binding limits, complete transfer-inclusive wall timings, and actual external bytes; the cache does not sample hardware or invent calibration.
- A revision change invalidates old data immediately; pinned bytes stay charged, and the old completion returns Discarded. A confirmed retired device can release its old generation. Merely asking for cancellation or observing loss does not establish quiescence.
- Reuse existing `compute::add_vectors` for CPU reference/fallback, including bitwise validation, rather than introducing another kernel or evaluator.

## Worker integration contract

1. Establish the current adapter/graph epochs and acquire required resident inputs before planning. A key must uniquely identify immutable content and format.
2. Fill the existing Workload using actual elements, transfers and cold/warm state. Supply the measured EpochProfile only if current. Admission must include all external live/planned allocations (including upload/readback staging), actual largest binding, and new cache entries.
3. Call prepare_route; on CPU, skip GPU allocation. On GPU, create admitted resources (insert_with for completed cache allocations). A failed allocation or device/dispatch/validation failure must use the existing CPU fallback. The same worker owns admission; no parallel admission may omit still-live external bytes.
4. Keep acquired tokens through GPU completion. After a fence/readback, finish the token with discard=true for cancellation. Publish only current-epoch results. Drop no busy cache on shutdown without completing or retiring its device. Reusing cache handles requires no independent retained clones outside the cache.

The desktop graph evaluator and vector adapter are not wired to this new cache by this PR; #885 owns the separate adapter work. An integrator must wire these calls, supply true allocation sizes, and add cross-kernel resident dispatch, including fences. A dropped pin token remains charged until confirmed retirement; this conservative behavior cannot be treated as completion. The cache does not make exact CAD use f32, and this is not an implementation of a new GPU backend or a claim of Intel Arc compatibility.

## Validation status

Ten authored unit tests cover LRU and pins, epoch invalidation, distinct keys and wrong-cache tokens, rejection without allocation or eviction, allocation failure and actual handle drops, entry cap, measured route including transfers and binding limits, stale timing profiles, budget reduction/retired device, and existing CPU fallback using a simulated device-loss adapter.

Reproduce:
```sh
cargo test --locked --lib compute_policy::residency::tests
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

Local git DNS, Rust/Cargo/rustfmt unavailable. Source and diff reviewed; native compilation, tests, formatting, CI Check, hardware and performance are not verified. Draft until exact-head CI is green and reviewed. No speedup, power saving or Intel Arc physical-device result is claimed.
