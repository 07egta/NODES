# Existing-probe session replay and regression triage

This is a **measurement protocol and advisory detector**, not an optimization or a new product performance result. It is independent of the pending product-perf (#982), perf-suite (#983), integrated-perf (#1205) and corpus (#1533) proposals. Those proposals supply broader paired workload runners; this tool concentrates on replaying the raw evidence from four independently collected whole sessions, including the existing main canvas and Feather probes. Do not adopt overlapping runners blindly. No existing PR, production Rust, fixtures, Cargo configuration, or existing CI is changed.

## Measurement scope

| Category | Existing source | Recorded quantity |
|---|---|---|
| Evaluation | examples/coverage_perf.rs, schema 2 | 10/100/1,000/10,000/MAX_NODES chain cold and warm evaluation, median of 50 edits per process |
| Geometry | same example | planar grid mesh area, topology audit and subdivision; Data Tree flatten/graft/unflatten |
| Memory | examples/feather_memory_benchmark.rs | GNU time process peak RSS (KiB), elapsed ms, exact checksum of the fixed 16,384-item × 1,000 unflatten workload |
| UI | src/canvas_perf.rs | headless egui canvas drawing + tessellation, four existing scenarios, 10 internal warmup frames and 80 measured frames, per-process p50/p95 |
| Startup (optional) | existing --startup-probe, --software-rendering | process launch to successful exit after screenshot marker, including teardown and harness overhead; fresh settings folder |

The startup duration is not first-pixel or input-ready latency, and is not OS-cold startup. Headless canvas CPU timing is not displayed FPS, GPU load, or input-to-photon. Memory is a whole-process peak on Linux, not retained heap, GPU memory or Windows working set. Windows memory is explicitly unmeasured rather than guessed. GUI startup requires an actual desktop; do not substitute an unavailable display with zero. No speedup percentage is asserted.

## Collect four independent sessions

Use Python 3.10+, Git and the same Rust/Cargo toolchain and machine. Install the normal NODES desktop build prerequisites. GNU time is needed for the Linux RSS metric. Ensure enough disk and time for four independent release builds; close competing work. Pin A and B by full SHA in two clean checkouts. Run one copy of the audit script from the candidate checkout against both revisions, using output folders outside both checkouts. Replace paths below; the environment label must accurately describe power plan, drivers and build configuration. Do not publish a private hostname or other sensitive metadata without review.

```text
python scripts/perf_session_audit.py capture /work/A /results/A1 --environment-label "same test machine, AC, fixed power plan"
python scripts/perf_session_audit.py capture /work/B /results/B1 --environment-label "same test machine, AC, fixed power plan"
python scripts/perf_session_audit.py capture /work/B /results/B2 --environment-label "same test machine, AC, fixed power plan"
python scripts/perf_session_audit.py capture /work/A /results/A2 --environment-label "same test machine, AC, fixed power plan"
python scripts/perf_session_audit.py compare /results/A1 /results/B1 /results/B2 /results/A2 --output /results/comparison.json
```

On Windows the same commands use Windows paths, e.g. C:/work/A. Add --desktop-software-startup to **all four** capture invocations only on a suitable interactive desktop. Do not run two captures simultaneously.

Each capture verifies the checkout SHA and clean status before and after, uses a new temporary Cargo target, builds release --locked, records source/binary hashes, toolchain, OS, CPU, logical CPUs, host, CI flag and operator-supplied environment. One complete process round is discarded as warmup; seven fresh process rounds are retained. Existing workload correctness checks must pass. Coverage's runtime and compile-time SHA must match. No timing includes Rust compilation, but repeated builds can affect system temperature. Capture leaves no successful session.json on failure; partial logs are not a valid session. Timeouts and build failures can leave incomplete logs.

Keep the complete session folders; compare reparses the raw per-run outputs and refuses mismatched summaries or missing files. This is consistency validation, not cryptographic attestation. Only matching fixture hashes, recorded environment, observed metric sets and missing-category declarations are comparable. Build-input hashes are recorded for inspection rather than required equal (a dependency or compiler configuration change can itself be the regression); use the same actual configuration and inspect differences. Changes to fixed fixture source require a separately reviewed common fixture/protocol before comparison. Other Cargo config/driver settings are operator-controlled and not fully attested.

## Advisory classification

For each metric, independently compute the seven-sample medians and maximum median absolute deviation (MAD) of A and B. A session flags a suspect if the median slowdown exceeds or equals max(25% of baseline, 0.5 ms or 1,024 KiB, 3 × MAD) and every candidate sample is above the baseline median. High noise or a threshold-crossing slowdown without agreement is inconclusive. The two reversed sessions must both flag a suspect before the final result is repeatable_suspect; two no-signal sessions yield no_signal; all other combinations are inconclusive. This is intentionally conservative, provisional, not a significance test and not a required merge gate. Small or noisy regressions may be missed. Shared CI noise, thermal drift, and host/image changes cannot be eliminated by this protocol. Re-run on a quiet, same-machine Windows target before making a performance claim. For an A/A control, use the same revision for A and B.

## Verification

```text
python -m unittest discover -s scripts -p test_perf_session_audit.py -v
```

Tests are synthetic protocol checks, not NODES timings. The dedicated path-filtered CI runs only these Python tests on Linux and Windows at the PR head; ordinary product CI remains unchanged. The full capture is opt-in and was not run in the authoring environment (no Rust toolchain/direct Git transport or interactive Windows graphics). No actual performance results are provided.
