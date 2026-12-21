# Longest List / Repeat Last padding audit

Base: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.

## Scope and compatibility

The generic `ItemMatches::next_into` on main already borrows the original
slices, clamps each index to the final item, and reuses a caller-owned tuple
buffer. It does not materialize a padded input list. Do not introduce a second
matching engine or rewrite that code: #1186 owns the item cursor work and #829
owns reference-stream preallocation. #865 covers shared GH1-derived fixtures,
#972 covers tree storage, and #1003 covers separate list operations.
The existing single-output `SetMatchLength` adapter in `src/gh_sets.rs` is
a distinct remaining opportunity: for a short nonempty first list in Longest
mode it collects the prefix into the result Vec, then grows it repeatedly
while padding. This change allocates the bounded final capacity before copying
the prefix and repeats the last item into the same output storage. It does
not eliminate the required owned output, change Value ownership, or touch
Shortest, Cross, the shared matcher, graph evaluation, or tree storage.
The existing mode checks, limit and empty-source behavior remain unchanged.

- [McNeel Chapter 2, section 2.4](https://developer.rhino3d.com/en/guides/grasshopper/gh-algorithms-and-data-structures/data-structures/):
  Long matching repeats the final item of the shorter input.
- [GH_DataComparison API](https://developer.rhino3d.com/api/grasshopper/html/T_Grasshopper_Kernel_GH_DataComparison.htm):
  Longest is the default and runs to the longest input.
- [GH1 data matching 0.9](https://www.grasshopper3d.com/page/data-matching):
  branch-path selection has additional rules. The current NODES ordinal
  count/depth/port policy, explicit empty branches, empty source producing
  no values, and nonempty source with an empty comparison list remaining
  unchanged are NODES contracts, not captured GH runtime oracle results.
  Only the Repeat Last option of the standalone Long List component is
  represented here; other extension options and dynamic outputs are out of scope.

## Fixtures and benchmark

```sh
cargo fmt --all -- --check
cargo test --locked --test longest_list_padding
cargo clippy --all-targets --locked -- -D warnings
cargo run --release --locked --example longest_list_padding_benchmark
```

The tests cover singleton/empty input, positional repetition, very unequal
lengths up to 16,384, signed zero, mixed point/mesh data with Arc pointer
identity, invalid mode input, limit rejection and graph-level sparse branches.
The benchmark checks complete output equality, reports nine alternating
samples' median aggregate ns and a separate counting-allocator pass
(allocations, reallocations, cumulative requested bytes). The counters
are disabled during timing. Cumulative requested bytes are not live memory,
peak RSS, nor necessarily bytes actually copied by the allocator.
The local legacy kernel uses the exact valid-input output loop from the
base; the current path includes adapter dispatch and validation. For fair
full-adapter before/after timing, copy this example unchanged into a clean
base checkout and compare its current columns with the candidate's current
columns on the same machine, release settings, and allocator. Do not
interpret a kernel-versus-adapter comparison as an end-to-end speedup.

Source-level comparison: the padded path makes one final-capacity reservation
and requires no Vec growth for subsequent pushes; the old prefix-sized
collection may grow when the target exceeds its capacity. The no-padding and
Shortest paths still use the original collection. Output clones and final
logical item count are unchanged. Actual allocator metrics are platform-dependent.

An independent JavaScript positional model compared 16,641 length pairs
(0..128 on each side), 1,414,528 output items and object identity against
the original prefix-plus-repeat loop, with no mismatch. This is not a
compiled Rust test or a GH runtime oracle.

Native cargo/rustc/rustfmt and direct GitHub Git transport were unavailable in
the authoring environment. Native timing, allocation figures, compile/lint
and test results are not asserted; exact-SHA CI and the release comparison
remain gates before merging.
