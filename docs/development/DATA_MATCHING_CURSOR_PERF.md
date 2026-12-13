# Matching cursor performance and preservation audit

Base: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`. Related existing PRs: #829 (stream expansion and optional GH1 topology), #972 (path/storage), #865 (conformance). Do not replace or duplicate their work. Existing main already uses a lazy ordered BTreeMap lane iterator and caller-owned tuple buffers; branch matching and output-tree construction remain unchanged in this increment. The only production change is ItemMatches' private lane representation and tuple traversal.

## Contract

- McNeel's [Chapter 2.4](https://developer.rhino3d.com/en/guides/grasshopper/gh-algorithms-and-data-structures/data-structures/) documents shortest truncation, longest last-item repeat, and Cartesian cross reference.
- [GH1 data matching since 0.9](https://www.grasshopper3d.com/page/new-data-matching-in-0-9) documents a different master-path policy. Preserve NODES' current count/depth/first-port selection and last-port-fastest tuple order; do not claim full GH1/GH2 topology compatibility.
- Keep port cap, empty inputs, cardinality overflow, MAX_ITEMS, weight limits, cancellation and output paths; no public Tree/Path/Branch or method signature changes.

## Performance

For K emitted Cartesian tuples and P ports, the old cursor performs K*P remainder operations and K*P integer divisions at the source level, and reverses K reference buffers. The replacement fills in forward order, then carries across mixed-radix lanes, without divisions/remainders/reversals. It keeps one lane-vector allocation (one additional usize per lane), does not add per-tuple allocation on next_into, and does not claim a measured speedup or reduced peak memory. Shortest no longer clamps each index; Longest retains last-item clamping. The allocating Iterator API still returns an owned vector.

## Verification

The regular integration tests run under the existing Check workflow; the ignored test is for paired release timing. Use identical fixture source in both worktrees:

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --test data_matching_cursor
cargo test --all-targets --locked
cargo test --release --locked --test data_matching_cursor matching_release_fixture -- --ignored --nocapture --test-threads=1
```

Record exact git SHA, compiler, hardware, fixture hash, medians and maxima. To measure baseline, copy only tests/data_matching_cursor.rs to a detached worktree at the base SHA and run the same release command using an independent target directory. Timings are informational, not a noisy CI gate. The branch and reference cases cover 10,000 sparse paths including explicit empties and last-branch repetition; reference timing includes output validation and destruction. The local environment has no Rust tools or GitHub git transport, so native results are pending.
