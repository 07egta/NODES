# Legacy evaluator cache membership pruning

Pinned base: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. No topology sort, dependency revision, output comparison, kernel, cache eviction, native port, serialization or public API change.

## Scope and coordination

Main already short-circuits unchanged input revisions and unchanged successful outputs. Every evaluation returns all outputs and per-node timings, and public graph fields can be edited directly. Therefore blindly trusting a dirty list or skipping validation is not sound. This patch only removes redundant membership-index construction and cached-ID traversal before the existing phases.

- Empty cache: no membership work.
- Strictly ordered contiguous IDs: prove membership by consecutive range cardinality; remove only the cache keys outside the inclusive range using ordered map range queries. No new tree/set, no linear cached-key scan.
- Strictly ordered sparse IDs: ordered merge, at most one pass per sequence; no new membership set.
- Empty graph or unordered imports: unchanged set-based membership test.
- Preserve removal order, cache accounting and existing eviction policy through `remove_cached`. No allocations indexed by an ID.

Related drafts checked: #934 (remote/levels), #937 (cache accounting), #976 (phase 2 scheduler), #1185 (graph topology), #1183 (compensating/disjoint edits), #1181 (phase measurement), #1205 (general paired performance), #1216 (UI deletion), #1130 (native ports), #838 (demand). No dependency. Shared engine.rs changes require integration review. The #1216 GUI deletion fixture is distinct from exact cache ID membership and reuse.

## Expected evaluation counts

| Authored graph nodes | Cold computed | Warm computed | Local edit computed | Middle branch removal computed | Restore same IDs computed |
|---:|---:|---:|---:|---:|---:|
| 100 | 100 | 0 | 3 | 0 | 2 |
| 1000 | 1000 | 0 | 3 | 0 | 2 |
| 10000 | 10000 | 0 | 3 | 0 | 2 |

These are fixture assertions, **not observed Rust results**. Cached count equals remaining node count minus computed count; every node's cached flag and exact scalar result is asserted against an independent oracle and fresh evaluator. Also covers high IDs, singleton, lower/upper interval contraction, reordered sparse imports, empty graph and same-ID restoration. The phase timings are whole-evaluator timings, not isolated membership timings.

## Reproduce

Run `cargo test --locked --test cache_membership_incremental_dec08 -- --nocapture --test-threads=1` on the exact head. For raw timing samples run `cargo test --release --locked --test cache_membership_incremental_dec08 cache_membership_timing_samples -- --ignored --nocapture --test-threads=1`. Copy this *unchanged test file* into a detached worktree at the pinned base and run the same commands. Keep the first warmup excluded; compare matching per-scale/phase samples, preferably alternating base/candidate invocations on a quiet machine, and report median and raw values. No universal speedup threshold. Existing `Check` runs all-target tests but checks the PR merge candidate, not the literal head checkout. The existing opt-in performance workflow is skipped for Draft PRs. Do not interpret absent timing logs as a measurement.

At submission: local Cargo/Rust unavailable; direct clone DNS blocked. An independent JS differential model compared 12000 deterministic ordered/dense/sparse/reordered/empty/high-ID membership cases with the set oracle; this is **not** a Rust test or measured application speedup. Rust fmt/check/Clippy/tests and actual time comparison remain unverified until CI or a real Rust environment runs them. Do not merge.
