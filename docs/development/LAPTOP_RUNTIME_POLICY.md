# Laptop runtime policy and opt-in diagnostic snapshot

Refs #1352, #1379, #1382 (partial; do not close). Stacked on #937
(ab4516e51605fd17280a66e66b46a22ee6bdc86b) because that PR already
owns the LRU, byte estimate, admission and clearing APIs. Latest main
inspected: 29305e2b9b9015ac1143966cab004438eed03623; parent is 120
commits behind main and 3 ahead at inspection. Do not merge this stack as
a replacement for current main. Rebase/integrate #937 first, then port this
adapter and rerun all tests.

## Product behavior

The desktop status bar adds 性能. Normal mode retains existing 256 MiB
estimated result-cache default and up to 8 evaluation workers; manual
budget 0–4096 MiB, zero disables cache only. Saver caps at 64 MiB and two
workers. Observed available physical memory below 1 GiB enters pressure
mode, at or above 2 GiB leaves it; unknown readings retain prior pressure
state. Pressure caps estimated cache at 16 MiB and workers at two.
All values are proposed settings, not hardware-tuned measurements.
Changes queue an ordinary evaluation, not a document edit; memory checks
and trimming happen at request boundaries only, not on idle timer or
during kernel execution. Document replacement and recovery clear retained
cache through its existing API; adopted output and unsaved data remain
owned by the existing application. These settings are session-local and
do not change .morph, geometry precision, preview or export semantics.
The cap is not a hard process-wide limit and cannot prevent all OOMs.

The latest adopted report records revision, node count, policy,
estimated cache bytes/entries/evictions and memory availability. Optional
detail records evaluation wall time, diagnostics wall time, Windows
process CPU time delta (all threads), process working set/lifetime peak on
Windows and RSS/VmHWM on Linux, and explicit null GPU/VRAM/power values.
JSON copy is local; no names, graph contents, paths, network or disk writes.
No GPU utilization, GPU timing or power is fabricated. No per-node
exclusive-phase, allocator or renderer instrumentation is added here.
Linux /proc/meminfo reports host memory; cgroup limits are not covered.
macOS and other targets report unavailable memory, not zero.

## Ownership and integration

Audited #1203 app/diagnostics wake scheduling; #1181 evaluator phase
probes; #1191 Boolean phases; #1015 Windows session CPU/RSS and physical
AB/BA; #1099 GPU residency; #885 GPU scratch/routing; #1184 retention
fixture; #1130 and #1165 typed-port evaluator. #937 owns cache algorithm
and estimated byte model; this branch only consumes its public APIs.
#1203 touches nearby worker and status UI: reconcile actual hunks when
stack is rebased. GPU caps and retirement must be connected to #1099
and #885 after those APIs land; neither is duplicated here. Existing
Graph Debugger and --ui-profile remain intact. No new dependencies.

## Tests and evidence

Run these commands on the exact candidate, after installing the existing
desktop build dependencies:

    cargo fmt --all -- --check
    cargo clippy --all-targets --locked -- -D warnings
    cargo test --locked --bin NODES laptop_perf -- --nocapture
    cargo test --release --locked --bin NODES laptop_mode_release_ab -- --ignored --nocapture

Run the last command in fresh processes; retain raw JSON and warm p50/p95.
The ignored test performs 5 AB/BA blocks, cold + 15 warm requests per
mode, 256 independent mixed sphere/number nodes, exact output equality
with normal oracle, cache-budget bounds. Separate regressions cover zero
budget, document switch, hysteresis, missing sensors and Windows/Linux
OS smoke. It is a same-binary policy comparison, not baseline vs
candidate release measurement or an energy test. Tests not executed in
connector environment: no Rust toolchain and direct git DNS blocked.

Physical Windows protocol: use #1015 matched sessions and #1203 idle
procedure after integration; same 16 GiB Intel Arc laptop, display,
battery/AC state, power plan, driver, temperature and project. Repeat
normal/saver in AB/BA order, with profiling off/on separately. Record
wall p50/p95, GUI --ui-profile, working set, process lifetime peak,
system commit, dedicated/shared GPU memory from OS tools, actual adapter
and workload/output correctness. Use measured watt-hours or external
meter only if supported; record sensor/meter and interval, otherwise
null. Test long edit and small/large project alternation, recovery,
pressure transition and resource release. Compare base and candidate
release binaries on the same machine, record exact SHA and binary hash.
No physical readings or speed/power improvement claimed yet.

## Remaining
Pressure detection while idle, active-work admission, preview/LOD changes,
GPU timestamp/transfer metrics, GPU eviction and physical laptop
measurement remain open. Exact CPU/GPU precision and save/export parity
need integrated end-to-end checks, especially native multi-port migration.
