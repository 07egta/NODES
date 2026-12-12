# GH1 Data Tree conformance: documentation-derived tests

Base main: `e80abc7d6065e85165fdfe01c1f1674001404447`.
Related: #258 (closed umbrella), #401 / #687 (Path and Null), #829 (matching
and flatten implementation). #829 edits `src/data_tree.rs`; #687 edits
`src/data_tree_nodes.rs` and the shared Value model. This independent PR
adds coverage and a benchmark without editing either implementation or
depending on an unmerged PR.

## Sources and evidence levels

- McNeel [chapter 2, sections 2.4 and 2.5](https://developer.rhino3d.com/guides/grasshopper/gh-algorithms-and-data-structures/data-structures/):
  6 x 6 x 6 coordinate combinations; three-list matching tutorial.
- McNeel [chapter 3, sections 3.3 and 3.5–3.6](https://developer.rhino3d.com/en/guides/grasshopper/gh-algorithms-and-data-structures/advanced-data-structures/):
  branch repetition, flatten, graft, flip, path manipulation.
- McNeel [GH_DataComparison](https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.gh-datacomparison/):
  three matching modes.

The tests construct expected data independently. They are documentation-derived
examples or explicit NODES invariants, **not** outputs captured from a licensed
GH1 instance. Neither GH1 runtime parity nor GH2 compatibility is certified.

| Area | New coverage / expected contract | Known limitation |
| --- | --- | --- |
| Shortest / Longest | Three-list tutorial, exhaustive lengths 0–5 across three ports | Empty-list handling is NODES policy |
| Cross | 216 coordinate tuples in order, exact budget and 216 length combinations | Last-port-fastest order is a NODES contract; GH1 runtime order unverified |
| Flatten / Graft | Sorted sparse paths, 32 generated trees, empty paths, round-trip Unflatten | Mixed-depth collisions retain existing NODES semantics |
| Simplify | Idempotence and flattened-order preservation for fixed-depth sparse paths | GH1 exact simplification of mixed-depth or singleton trees unverified |
| Path Mapper | Reversible variable permutation | Item-index expressions and GH1 arithmetic unsupported |
| Flip Matrix | 72 rectangular dimensions, independent transpose oracle, double flip | GH1 ragged rows can contain null; current NODES rejects ragged rows |
| Path / Branch | Empty versus absent versus present item; signed 32-bit index and depth limits | No runtime Null value; do not conflate missing with Null |

No new dependencies, public types, serialization fields, geometry, importer,
control-flow or multi-output changes. Tests are intentionally confined to
the existing main API. No change to current behavior is implied by this PR.

## Reproduction

```sh
cargo fmt --all -- --check
cargo test --locked --test data_tree_conformance
cargo clippy --locked --all-targets -- -D warnings
cargo run --locked --release --example data_tree_conformance_benchmark
```

The benchmark prepares fixtures outside timed samples, warms up three times,
reports 21 samples' median and nearest-rank p95 in milliseconds, and includes
allocation/destruction of results. It covers 256, 4096 and 8192 item trees,
unequal branch and list lengths, and Cartesian products up to 16384 tuples.
Run on a fixed machine/build and record commit SHA, OS, CPU and profile for
comparisons. It does not measure RSS or end-to-end GUI or GH1 speed.

## Validation state

Connector inspection of main and PR file lists completed. This authoring
environment has neither Cargo nor reachable GitHub git transport, so Rust
compile, formatting, lint, test and benchmark execution are pending CI/local
verification. No timing values or passing-test counts are claimed. Keep this
as a draft until the exact head is verified. Follow-up: capture versioned
GH1 runtime fixtures, resolve #687 before implementing Null-padded transpose,
and evaluate #829 before changing core matching or Flatten.
