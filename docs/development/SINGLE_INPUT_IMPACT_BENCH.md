# Single input impact benchmark (existing evaluator)

Pinned initial main: `ce63f51c848f4d91eea199396165a292f2e11f2d`.
No production code or cache/scheduling changes. This is a within-version
retained-cache vs empty-cache comparison, not a before/after optimization.

## Scope and independent oracle

Two Number roots (3 and 17), with 100, 1,000 or 10,000 Add leaves, each
with a unique literal b equal to its ID. A selected fraction of leaves
(0, 1, 10, 50, 100%) reads root 0, and the rest reads root 1.
Change only root 0's Number value from 3 to 7. All nodes remain enabled;
no graph rewiring, rendering, demand slicing, compiler, remote connections,
or geometry work. Root 1 is an unchanged control even at 100% leaf fanout.

The expected counts below are **oracle predictions, not executed results**.
The full evaluation uses a new Evaluator on the same edited graph. For N
leaves and A affected leaves, expected incremental computed = A+1,
cached = N+1-A; full computed = N+2, cached = 0.

| Leaves | Total nodes | Computed, 0% | 1% | 10% | 50% | 100% | Full |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 100 | 102 | 1 | 2 | 11 | 51 | 101 | 102 |
| 1,000 | 1,002 | 1 | 11 | 101 | 501 | 1,001 | 1,002 |
| 10,000 | 10,002 | 1 | 101 | 1,001 | 5,001 | 10,001 | 10,002 |

The fixture checks all node IDs' cache flags, successful root-only scalar
trees, exact scalar bits from the independent arithmetic oracle, both
global counters and equality with a fresh run. The ordinary test exercises
five small cases; the ignored matrix tests both worker caps (1, 4), all
three scales and five fractions, with 10 independently primed AB/BA pairs
per cell (300 paired observations per OS). Each pair has exactly one edit.

Measure monotonic elapsed wall time around Evaluator::evaluate only.
Construction, mutation, initial cache priming, equality checks and report
serialization are outside the timer. Full vs retained order alternates.
Both paths include graph traversal, key matching, output materialization
and scheduler work; computed is a top-level cache-miss count, not the
count of nodes visited, which remains N+2. Worker caps are not proof of
actual concurrent CPU use. Scalar results do not generalize to geometry.

## Run

Use the same locked dependencies and release profile, and close other
heavy processes when comparing timing. Do not compare absolute times
from different runners as if measured on the same hardware.

```sh
git rev-parse HEAD
rustc -Vv
cargo -V
cargo fmt --all -- --check
cargo test --locked --release --test single_input_impact_bench single_input_impact_oracle -- --nocapture --test-threads=1
cargo test --locked --release --test single_input_impact_bench single_input_impact_matrix -- --ignored --nocapture --test-threads=1
```

Retain raw sample rows and summary rows (median, nearest-rank p95, min
and max in milliseconds). With ten observations p95 equals the max; it
is only a descriptive statistic, not a tail-latency guarantee. Pair
indices are 0 through 9, AB is incremental first. Compare medians per
cell (full / incremental when the denominator is positive) alongside
raw observations and environment. No timing threshold or speedup is
asserted. Dedicated PR workflow checks out the literal PR head on
Windows and Linux, records OS/CPU/RAM/toolchain/commit/build profile,
checks all rows were produced and uploads exact-head evidence. These
are hosted runner results, not physical laptop measurements.

## Overlap audit

- Main `tests/engine_perf_tests.rs`: linear first/tail edit and unchanged
  output cutoff; this fixture changes fanout fraction at fixed depth.
- #1181: chain/group phase instrumentation and tail edit; no instrumentation here.
- #1183: simultaneous compensating/disjoint edits; only a single edit here.
- #1184: mixed payload retention; not measured here.
- #934, #937, #1758, #1759, #1769: production evaluation/cache proposals;
  none are prerequisites or changed by this test.
- #1130: native multi-port evaluator; this fixture targets existing legacy
  Evaluator only, not the unmerged native port implementation.

## Evidence at authorship

Initial main Check run 48285624337 was pending; its auto-merge run was
cancelled. The authoring environment has no Rust/Cargo/rustfmt and direct
GitHub checkout failed DNS. Source inspection is not execution. Until the
exact candidate SHA's jobs finish and produce evidence, actual counts,
times, compilation, formatting, and CI success are unverified.
Keep the PR draft and do not merge or enable auto-merge.
