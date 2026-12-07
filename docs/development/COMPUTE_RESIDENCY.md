# GPU resident data admission (#163, #164, #171)

Base main: `b6adb9e7688104acc1971ac87c617ca8b9fc0699`.

## Scope

The existing `compute_policy::choose` compares exact workload signatures and requires a five-sample, 20% end-to-end wall-time margin for Auto. PR #885 independently owns the vector wgpu adapter, reusable scratch buffer allocation, explicit warm calibration and benchmark. This task does not edit those files or duplicate that work. Historical #175 and #422 implement reference/fallback and adapter receipts; #132 is the earlier compiler coordination note. #777 is the dependency upgrade; no dependencies change.

Provide a worker-owned, kernel-neutral admission/cache API for **actual owned handles** to completed resident allocations. The cache must distinguish device generation, graph revision, producer, input and kernel revisions, output and data format. Admission must account for live pinned allocations and external/transient bytes; eviction must never remove a still-in-flight handle. Explicit completion after fence/readback releases a pin; a revision change invalidates old results without freeing pinned allocations prematurely. Route decisions reuse the existing policy; caller supplies real measured profiles and actual adapter limits. No new GPU kernel, renderer, graph evaluator, or benchmark.

Conservative default: 16 MiB logical resident budget, configurable; not an Intel Arc VRAM measurement. Explicit graph revision changes invalidate the whole cache to avoid stale re-publication; no fine-grained cross-revision reuse yet. The existing GL-only wgpu path is not changed. GPU chaining and production integration require backend/graph ownership and are not claimed by this API alone.

## Validation status

Implementation and unit tests pending. Local git DNS, Rust/Cargo/rustfmt unavailable; no native build, performance or Intel Arc measurement claimed. Draft until exact-head CI is green and reviewed.
