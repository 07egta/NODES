# Cold connected fan-out benchmark

Scope: the existing ordinary Evaluator, without scheduler, cache or production
code changes. One Series node supplies the same ordered numeric list to all
independent Add leaves (one wire per leaf). No deep chains, incremental edits,
GPU claims, or isolated unconnected-node workloads.

## Reproduce

From a clean checkout of this benchmark commit, with the locked dependencies
and the documented Rust toolchain (1.100.0 for the dedicated CI):

    git rev-parse HEAD
    rustc --version --verbose
    cargo --version
    cargo run --release --locked --example cold_connected_fanout > results.jsonl

Set NODES_BENCH_SHA to the exact git HEAD if running manually; the CI verifies
the checkout and sets it automatically. Use the same profile, machine, CPU
power policy and toolchain for comparisons. Windows and 64-bit Linux process
CPU clocks are implemented; other targets are explicitly unsupported.

Matrix: widths 4, 32, 128, 512, 1024; items per leaf 1, 64, 256; requested
worker caps 1, 2, 4, 8; 11 cold samples per case (660 total). Every sample
creates a new Evaluator; graph construction, output checking and destruction
are excluded. Alternate cap order per repeat. The first evaluation in the
process is retained; this measures cold evaluator state, not OS-cold startup.
The fixture has depth two and exact leaf item count width * items.

Each evaluation must compute width + 1 nodes, cache none, return every
expected output at path {0}, and preserve each item (3 + 2*i + leaf offset).
Every node timing must be present and not cached. Failed or incomplete results
must not be interpreted as benchmark evidence.

## Reading evidence

- Wall clock: median/min/max across 11 trials. Relative speedup is median wall
  at cap 1 divided by median wall for that case; no absolute latency gate.
- Process CPU: user + kernel time for all threads during the evaluation,
  measured by CLOCK_PROCESS_CPUTIME_ID on Linux and GetProcessTimes on Windows.
  Effective cores = sum CPU time / sum wall time; normalized CPU percentage
  divides this by available logical CPUs. Requested caps are not actual worker
  counts; existing scheduling thresholds, OS limits and thread creation can
  prevent parallel execution. Windows short measurements can quantize to zero.
  CPU clock calls straddle the wall clock and add small sampling overhead;
  results are process-level averages, not per-core occupancy or energy.
- Throughput: leaf numeric output items per second, calculated using median
  wall time. Compare widths at fixed items and items at fixed width separately.
  Larger cases exercise both data matching and output storage, not just addition.
- Do not infer scaling for geometry workloads, GUI latency, or physical
  laptop thermal/power behavior from this synthetic numeric workload or CI VM.
  Repeat runs on a dedicated Windows machine before making performance claims.

The isolated workflow checks out the exact PR head, runs release measurements
on Windows and Linux, records the compiler, fixture hash, CPU and OS, prints raw
JSONL and uploads both results and environment. Partial output after a failing
job is not a successful result. CI status must be tied to the head SHA.
