# HYPER SPEED Ω06 — memory / data structures

## Increment 1

Audit: main Data Tree uses BTreeMap<Vec<u32>, Vec<Value>>; geometry payloads already use Arc. Evaluator already has logical-weight cache eviction; this is not a measured byte/RSS limit. Do not introduce another geometry-sharing layer or weaken logical resource checks.

- Flatten reserves the output once and avoids one temporary path per input branch.
- Unflatten streams borrowed items into destination branches instead of cloning a full intermediate flattened tree. Each item is cloned once rather than twice; geometry remains shared.
- Flip Matrix creates one path per output column instead of per matrix element; exact-size map/collect supplies the output list.
- Validate destination logical weight before allocating destination lists. Preserve path ordering, empty branches, signed zero and shared payloads. No public type, schema, precision, dependency or unsafe changes.

Related open PRs: #222 already optimizes Reverse and modifies the same file (different functions; reconcile at merge), #236 bounds evaluation batches, #239 reduces canvas allocations, #201 prunes only retained branches, #212 extends Sets/Trees. Do not duplicate these or bypass their checks. Final integration uses the common PR queue.

## Reproduce

Run on exact base and candidate with identical Rust toolchain and release settings:
```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --locked --test hyper_speed_omega06
cargo test --locked --test data_tree_tests
cargo test --locked --release --test hyper_speed_omega06 --no-run
```

For a fair base comparison copy the new test fixture unchanged into a clean baseline worktree. Run the emitted test executable directly (not cargo) on Linux using `/usr/bin/time -v <test-executable> --ignored --exact repeated_repacking_workload --nocapture`. Record median elapsed time and peak RSS across at least 5 fresh processes; use /proc/PID/status VmRSS samples for resident memory and a profiler such as heaptrack for allocation counts (separate runs, same workload). On Windows sample WorkingSet64 and PeakWorkingSet64 of the test executable; compare within OS only. Longer soak: increase iteration count identically in both worktrees and sample every second; include idle and drop phases. Test executable startup and allocator retention contribute to RSS. No measured improvement is claimed.

## Status

Rust/Cargo absent locally, direct GitHub DNS unavailable. GitHub connector used to save changes. Compilation, fmt, Clippy, tests, timing, allocation counts, RSS and Windows/Intel Arc verification pending. Draft until CI passes. Remaining: graph snapshots/COW, undo deltas, cache byte accounting, memory profiling of mesh construction, GPU buffers, and full PR integration. Avoid global representation changes until measured evidence and coordination.
