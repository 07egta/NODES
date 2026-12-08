# CPU scheduler 1357 / 1367: integration and verification

Refs #1357, #1367 (partial), #262, #171. Inherits #976 (head `89398a82b12fb5fd80f2e8563377acdce100371b`, existing Check 47780999312 Linux/Windows success). Main baseline `29305e2b9b9015ac1143966cab004438eed03623`; the four modified existing files in #976 (Cargo.toml, Cargo.lock, engine.rs, engine_perf_tests.rs) had identical blob IDs at its original base and the new main. The integration commit has both parents; do not merge both branches independently. #838 demand evaluation, #1203 UI wakeups and #1015 Windows desktop session telemetry remain separate.

## Policy
- Reuse private Rayon work-stealing pools and indexed results from #976; no graph planning, cache, port or publication changes. At most eight independent node slots; encourage splits of one node. Do not subdivide geometry kernels or change numerics.
- Reserve one logical CPU (two on 12+ logical CPUs), cap at eight, always allow serial execution. A requested cap is an upper bound, not a promised thread count. Unknown availability -> serial. This is a conservative heuristic, not a P/E topology or power-mode detector.
- Admission counts the entire active private pool capacity across callers, including a reused larger pool. On contention fall back immediately to serial rather than block for a permit or rebuild the pool. RAII releases permits on unwind. The budget does not bound unrelated threads, external Rayon work, simultaneous serial callers or idle cached pools. Pools remain per caller; this is not a global executor or fairness guarantee.
- Preserve cancellation latch, index-based publication, eight-node retained-output batch cap and nested serial fallback. No fixed affinity, QoS changes or thermal-limit overrides. A long non-cooperative node can still delay cancellation.
- Default behavior changed even for explicit high caps: reserve foreground headroom rather than saturate detected logical CPUs. The cap heuristic may sacrifice throughput; tune only from matched physical data.

## Native tests
```sh
cargo fmt --all -- --check
cargo test --locked --lib engine::scheduler
cargo test --locked --test scheduler_latency_1357
cargo test --release --locked --test scheduler_latency_1357 -- --ignored --nocapture --test-threads=1
```

The new regression compares complete ordered outputs (including two division errors), concurrent evaluations, interrupted runs and warm recovery against a one-thread oracle. The ignored release fixture covers 256-node chain, 128 independent scalars, 2 independent meshes and 48 skewed meshes; requested caps 1 through 8; eleven cold-graph/warm trials each. The first cold sample runs on a fresh calling thread (pool creation included if selected); it is not an isolated spawn-cost measurement. Nearest-rank p50/p95, actual available logical CPUs, exact output equality and 2ms timeout overshoot are printed. The wake probe is only a scheduler responsiveness proxy, not a GUI event latency measurement. No hard wall-clock threshold. NA means no overlapping samples.

## Paired release procedure
On the same host and toolchain, copy the candidate tests/scheduler_latency_1357.rs onto a clean baseline worktree; use the identical fixture on both. Build release binaries before timing, run base/candidate/candidate/base in fresh processes; record both SHAs, fixture hash, compiler, CPU, OS, power mode and background load. Run the test binary directly with `--ignored --exact scheduler_release_matrix --nocapture --test-threads=1`. On Linux use /usr/bin/time -v for process peak RSS; Windows collect peak working set using physical process telemetry. Peak memory is process-wide, not per kernel. Record failures; do not silently discard incomplete trials.

Physical Windows Core Ultra: use same machine, plugged-in and battery runs at a fixed OS power mode, same thermals, brightness, workload and background activity. Test requested caps 1..8 and default separately; record input-to-frame p95 using actual GUI instrumentation (coordinate #1203/#1015), elapsed wall time, CPU/package energy (J) and temperature if available, peak RSS, and output parity. Repeat AB/BA after thermal stabilization. If energy sensor unavailable record NA, not zero. No fixed P/E affinity or safety-limit modifications. Report possible confounding from OS scheduler, shared runners and sampling probe.

No local Rust toolchain or direct GitHub clone; new SHA native tests, benchmark results, physical UI latency and energy/temperature are not yet verified. Do not claim speedup or energy savings, close either issue, or merge until exact-head CI and physical validation.
