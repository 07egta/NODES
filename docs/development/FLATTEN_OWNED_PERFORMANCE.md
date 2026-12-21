# Flatten owned-buffer optimization (2026-12-08)

Baseline main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.
Existing open PR #829 changes `flatten()` to introduce a selectable path and GH1 matching. This branch keeps `flatten(&Tree)` semantics and adds **only** `flatten_owned(Tree)`; integration should reconcile the shared `src/data_tree.rs` context with #829 rather than overwrite it.

## Contract

- Public GH1 SDK: https://developer.rhino3d.com/api/grasshopper/html/M_Grasshopper_DataTree_1_Flatten.htm . Flatten produces one branch; default path is `{0}`. The API permits a custom destination path, which is #829's separate scope.
- The current NODES contract always creates one branch `{0}`, including for an empty Tree and exclusively empty branches. Empty original paths are discarded; all original items are retained in ascending BTreeMap path order, with each branch's local order unchanged. Empty / absent paths are not conflated in source validation.
- Mixed `Value` variants, number bit patterns, and `Arc` geometry handle identities are preserved. The preexisting `MAX_ITEMS`, `MAX_TOTAL_WEIGHT / 2`, and path validity checks run **before** moving any payload.
- Borrowed `flatten(&Tree)` is unchanged, because it must preserve the input. New `flatten_owned(Tree)` transfers an owned tree, avoiding per-item `Value::clone`. The single-branch fast path transfers the original `Vec<Value>` buffer without allocating an item array; multiple branches allocate exactly one result item vector, then move handles into it. Geometry payloads remain reference-counted; no new deep copy or mutable alias is introduced.
- No Graft, Simplify, evaluator, `Tree`/`Value` layout, persistence or port changes.

## Reproduction

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --test data_tree_flatten_owned
cargo test --all-targets --locked
cargo run --release --locked --example data_tree_flatten_benchmark
```

Benchmark prepares owned copies outside the timed loop, tests exact output equality, then reports per-operation times for numeric / Arc-backed geometry fixtures with 1, 128 or 1024 branches. This isolates the Flatten function from the cost of upstream cloning or ownership conversion: **using `flatten_owned` only improves real workflows if the caller already owns its Tree**. This PR does not modify evaluator call sites to manufacture ownership, and it does not claim end-to-end speedups.

## Status and limitations

Authored Rust regression tests cover empty Tree, explicit empty branches, lexicographic ordering, signed zero, mixed values, large 16,384-item single branch, buffer identity, Arc pointer and count preservation, invalid paths, and capacity rejection. The local execution environment has no `cargo` toolchain and cannot resolve `github.com` for git checkout. These tests and release benchmark are **not** described as executed until exact-head CI/runner results are available. Peak RSS and timing must be collected on a Rust-enabled machine, with equivalent fixtures and the same compiler/profile. This benchmark measures operation time, not allocator counts or peak resident memory.
