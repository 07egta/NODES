# Windows desktop session performance protocol

Scope: physical Windows laptop CPU utilization and memory during settled idle and
active canvas gestures, using the actual desktop process and deterministic visual
fixtures. No product code, Cargo manifest, renderer or evaluation changes.

## Coordination and existing measurements

Main inspected at 7873f09f3c090fc8085627d0319a31f32060191e.
Refs #276, #171, #208, #33 (closed), #262, #210 (correctness prerequisites).
Do not close these issues. Existing main already has:
- `tests/engine_perf_tests.rs` and `scripts/compare_engine_perf.py`: paired
  evaluator regression gate (100/1,000/10,000 flow nodes; dev profile).
- `examples/coverage_perf.rs`: release graph, edit, Data Tree, mesh and native
  project I/O; correctness checks. See PERFORMANCE_PROTOCOL.md.
- `examples/mesh_topology_benchmark.rs`: up to 498,002 triangles, topology
  checks. `--startup-probe`: screenshot-verified startup marker, not input ready.
- `--ui-profile`: callback wall time, not presented FPS or input-to-photon.
- Open #982 and #983 already own paired cross-domain release benchmarks, startup,
  display-trace import and broad reporting. Their files and implementation are
  deliberately untouched; no dependency on either PR.

This increment adds a missing physical-desktop resource session, not a third
cross-domain benchmark. Use the existing main examples and CI for headless
timings. Do not compare historical dev numbers to release measurements.

## Status

No Windows laptop, graphical desktop, Rhino/GH or verified timing results in
this change. All goal cells remain unmeasured until evidence exists.
