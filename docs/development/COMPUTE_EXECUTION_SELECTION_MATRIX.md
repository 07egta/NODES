# CPU/GPU execution selection acceptance matrix

Refs #163, #164, #171, #172 (partial; do not close). Baseline main:
`1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`.

## Scope and dependencies

Production changes already have owners: #885 (wgpu session/calibration),
#1099 (logical resident admission), #1139 (bounded presets and hardware
receipts). This PR adds independent selection regression tests, not a second
scheduler, GPU benchmark, shader, renderer or graph evaluation implementation.

- Main `compute_policy::choose` accepts only exact workload receipts:
  adapter generation, kernel revision, elements, transfer bytes, cold/warm.
  It requires five samples and at least 20% end-to-end wall-time reduction.
- Main `compute::add_vectors` always computes the CPU reference, even for
  GPU dispatch. GPU wall time must include that verification, packing,
  submission, readback and waiting. Kernel-only timings do not establish
  a crossover. This contract is a verification gate, not a speedup guarantee.
- `PreferGpu` must not bypass resource, precision or availability checks.
  If a GPU-required custom workload has no CPU implementation (#172), a CPU
  route is a diagnostic/unsupported result, not permission to fabricate output.
- Main desktop wgpu uses GL, not DX12/Vulkan; #1139's separate tool tests
  different backends. Software adapters are not physical Intel Arc evidence.

## Deterministic policy fixtures (synthetic, not timings)

The vector fixture has two 16-byte uploads, one 16-byte readback and four
16-byte logical buffers per element. The 8 MiB budget is an illustrative
conservative shared-memory configuration, not detected VRAM or a new default.
Physical allocation, driver staging, other concurrent sessions and memory
pressure must be accounted separately by the integrating owner.

| Elements | Upload + readback (bytes) | Logical buffers (bytes) | CPU us | GPU wall us | Expected with 8 MiB budget |
| ---: | ---: | ---: | ---: | ---: | --- |
| 1 | 48 | 64 | 10 | 150 | CPU not faster |
| 64 | 3,072 | 4,096 | 15 | 160 | CPU not faster |
| 4,096 | 196,608 | 262,144 | 350 | 281 | CPU not faster |
| 4,096 | 196,608 | 262,144 | 350 | 280 | GPU measured |
| 65,536 | 3,145,728 | 4,194,304 | 4,000 | 1,800 | GPU measured |
| 262,144 | 12,582,912 | 16,777,216 | 20,000 | 6,000 | CPU resource limit |

At 262,144, a 16 MiB logical budget permits the synthetic GPU decision, one
byte less rejects it. A resident receipt cannot be reused for nonzero
transfers, or a warm receipt for cold initialization. Missing hardware,
stale receipts, zero times, fewer than five samples, exact CAD and six
accelerator failure types have separate assertions. The test-side route
bridge invokes the actual CPU reference and checks bitwise fallback output.

## Reproduce and interpret

Normal root integration gate:

```sh
cargo test --locked --test compute_execution_selection
cargo test --release --locked --test compute_execution_selection -- --ignored --nocapture --test-threads=1
```

Independent dependency-free CPU gate (Linux shell):

```sh
rustc --edition=2024 --test -D warnings -O scripts/compute_execution_selection_harness.rs -o /tmp/compute-selection
/tmp/compute-selection --test-threads=1
/tmp/compute-selection execution_selection::cpu_routing_overhead_receipt --ignored --exact --nocapture --test-threads=1
```

The exact-head workflow checks out the PR head SHA explicitly, compiles
the actual main source modules (not duplicated logic), runs regression tests
and prints five measured samples of 100,000 unavailable-adapter policy
decisions for each of five sizes. This measures CPU-side decision overhead
only; it does not measure CPU or GPU kernel throughput, real VRAM or power.
No timing thresholds are used in CI. The ordinary Check workflow still
provides formatting, Cargo check, strict Clippy and tests on the integrated
checkout.

For physical GPU crossover, use the existing #885 and #1139 fixtures on
Intel Arc and other physical adapters, recording OS, device, driver, backend,
power mode, cold and warm paired end-to-end medians, verified backend,
transfer payload, observed peak allocation and logical budget. Sweep sizes,
repeat with different transfer/resident states, and use the first measured
size with the required margin only for that exact workload; do not
extrapolate to untested sizes. CPU remains the default for unmeasured
workloads. Actual crossover/VRAM/power and Windows Intel Arc are unverified.

## Related CI observations (not this PR's verification)

- #885 head `7dcd37ea4c1f18c2a6cf92fadc998f20c7f20179`:
  [Check](https://github.com/07egta/NODES/actions/runs/47935115462) in
  progress; Linux formatting/check/Clippy completed successfully, tests
  and Windows not yet verified.
- #1099 head `8201a0b2356e2947e814fd0b47665cd4199f8d4b`:
  [Check](https://github.com/07egta/NODES/actions/runs/47823693350) failed
  at rustfmt in `src/compute_policy/residency.rs:765`; subsequent gates and
  Windows skipped. The owning PR should fix formatting and rerun.
- #1139 head `163baf7b4137dfe3a5346207a8693c6b9787ab12`:
  [Check](https://github.com/07egta/NODES/actions/runs/47843669893) and
  [CPU receipt gate](https://github.com/07egta/NODES/actions/runs/47843670114)
  reported success. The CPU gate is debug smoke, not a physical GPU receipt.

No local Rust compiler or physical GPU is available in this session.
The matrix inputs are synthetic, not fabricated performance results.
Do not merge until current exact-head and integration CI gates are verified.
