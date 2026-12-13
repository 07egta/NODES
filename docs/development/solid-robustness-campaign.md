# Solid robustness campaign

Run from the repository root. Six independent processes can cover exactly 100,000
distinct seeds. Use separate output files and retain them even if a process fails.
Each case attempts Union, Intersection and Cut (stopping at the first failure).

| Worker | First seed | Count |
| --- | ---: | ---: |
| 1 | 0 | 16667 |
| 2 | 16667 | 16667 |
| 3 | 33334 | 16667 |
| 4 | 50001 | 16667 |
| 5 | 66668 | 16666 |
| 6 | 83334 | 16666 |

Build once with:
`cargo build --locked -p solidcraft-kernel --release --example solid_robustness`

Run each range using the compiled executable, e.g.
`target/release/examples/solid_robustness 0 16667 shard-1.jsonl`.
Replay an individual failed seed by passing its value as the first argument and
1 as the count. Add minimized reproductions as integration tests; retaining JSONL
alone is not an automatic regression test. Do not count missing records as passes.

The harness reports legacy Boolean validity, retry diagnostics, elapsed time and
normalized volume identity residuals. Volume agreement is necessary but not a
geometric distance certificate. Results of the legacy API may be approximate;
inspect retry diagnostics. The strict API separately refuses uncertain recoveries.
This initial campaign does not benchmark fillets, trim, shell, G2 or general
surface error. Those require operation-specific independent oracles.

No 100k execution or Rhino superiority claim is implied by adding the harness.
