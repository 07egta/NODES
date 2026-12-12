# Integrated multi-port quality gate (#1049 / #1416 / #276)

## Scope and coordination

Baseline inspected: `29305e2b9b9015ac1143966cab004438eed03623`. Only new quality fixtures/workflow/docs; no production, dependencies, formats, evaluator, GUI, MCP or owner branches changed. Keep all Issues open.

| Existing work | Observed exact head | CI snapshot at audit |
|---|---|---|
| [#1159](https://github.com/07egta/NODES/pull/1159): XYZ/Dispatch cross-boundary, CLI/GHX and plain fan-out | `14050d84074a0b45948b111e0e7c4929f668ca45` | [Check success](https://github.com/07egta/NODES/actions/runs/47841787106), engine perf skipped |
| [#1130](https://github.com/07egta/NODES/pull/1130): native evaluator | `09ab7845f2e906ab4c988c7095732936ad80432b` | [Check failure](https://github.com/07egta/NODES/actions/runs/47938348284), engine perf skipped |
| [#1205](https://github.com/07egta/NODES/pull/1205): paired performance evidence | `c1b1aacb4cb2af373759b2b7154c94848bfd4362` | [Check success](https://github.com/07egta/NODES/actions/runs/47937153792), [performance queued](https://github.com/07egta/NODES/actions/runs/47937153915) |

Actual file lists checked for #1159, #1130, #1205, #1209 (native persistence mutation) and #1243 (plane/Dispatch sparse oracle). #1159's fan-out fixture has one point and many reroutes; this increment instead has four sparse point sources and repeated four-node diamonds with two **distinct** input slots per consumer, shared axes, three/four arithmetic stages, and a single terminal rewire. No dependency on open PRs.

## Reproduction and pass criteria

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
cargo test --locked --test multi_port_integration_quality -- --nocapture --test-threads=1
cargo test --release --locked --test multi_port_integration_quality mixed_diamond_performance -- --ignored --nocapture --test-threads=1
```

The new workflow uses the exact PR head SHA rather than silently measuring the synthetic merge commit; normal Check remains unchanged. The full 10k fixture is opt-in locally; workflow runs it in dev profile with a bounded job timeout, reports logs rather than claiming release speed. Re-run the command above in release on the target Windows Intel Arc laptop before using performance results for product decisions.

| Gate | Required evidence / criterion | Current scope |
|---|---|---|
| Mixed topology | Every authored and adapter endpoint equals independent integer coefficient oracle; exact sparse paths, order, empty branches; 100/1k/10k authored nodes; 12 transient adapters | Tagged adapter test, not native multi-output |
| Cache | Cold N+12, warm 0, dirty 1 computed; all other nodes cached; fresh reopened result identical | Adapter-level counters; not native shared-kernel calls |
| Persistence | Tag encode/decode equality; dirty graph fresh evaluator; normal .morph actual disk save/load of legacy copy and nested single-output Cluster | No same-format normal native multi-port preservation |
| Mutation smoke | 120 deterministic semantic wire mutations: unknown source/port/target/input, duplicate slot, cycle; invalid decoder must reject, valid independent wire reorder preserves results, failed CAS leaves encoded bytes unchanged | Not byte fuzz, not coverage-guided; no minimizer beyond seed/iteration/wire index |
| Cancellation | One-shot stop during safe preflight, no outputs, fresh request agrees; independent concurrent evaluator instances agree | No claim about in-flight kernel interruption, same-session race or Loom |
| Cluster + structured AI | Legacy XYZ materialization, real structured API rewire, nested single-output Cluster, reject edits to forbidden clustered graph without mutation, actual disk reload, 1/4 thread caps and oracle | Library/CLI contracts, not a real MCP client or GUI click path |
| Existing headless contracts | Run sparse XYZ/Dispatch, Cluster, structured AI Tree, CLI, graph and persistence tests from main on the same checkout | Tests must actually execute, not merely exist |
| Normal GUI | Windows physical: normal canvas XYZ, Dispatch, surface evaluation; visible distinct outputs, same-slot ordered fan-in/reorder/partial cut; Cluster, real Undo/Redo, save/reload; capture input and result | BLOCKED: current tagged beta and normal v1 differ; not tested |
| GH interoperability | GH1 version and native exported GHX fixture; GH2 separately; verify types, ordered wires, paths, units/tolerance and unknown metadata | UNMEASURED; no GH runtime or GH export |
| External AI | Real MCP/CLI on same GUI document: permissions, atomic operation, stale revision, cancellation, rollback, audit and Undo | UNMEASURED; current safe graph API rejects Cluster; #1031/#1036/#1415 |
| Product performance | Raw p50/p95/p99, RAM/CPU/power, startup input-ready <=1 s, display >=60 FPS, idle CPU <1%, 100k capacity; compare selected baseline and candidate on same physical machine | UNMEASURED for product targets; current MAX_NODES=16384 including transient adapters |
| Quality | Exact-head workflow, normal Linux/Windows Check, fmt/check/strict Clippy/all tests; no skipped/failed job counted as passed | Pending at authoring |

## Measurement interpretation

Each scale uses seven independent samples after one excluded warmup. Each sample uses a new evaluator, times tag encode/decode and cold/warm/dirty evaluation independently, checks all values outside timed regions, saves raw sorted timings and adapter counters. Nearest-rank p95 is the maximum for seven samples; no stable p99, speedup, or hard timing threshold is claimed. No peak RSS, GPU or Windows real GUI data are produced by this test; #1205 and #1015 retain their scope. A failed oracle is always a failure irrespective of timing. No timing sample is a performance pass without target-machine baseline and agreed budget.

The integration gate is **not fully satisfied** by a successful workflow. Keep #1049/#1416/#276 and parent #202 open until normal native ports, ordered same-input fan-in, native multi-output clusters, GH fixture, real AI session, physical machine and coverage-guided fuzz are integrated and evidenced at the same candidate SHA. #1385, #1386 and #1390 own broader fuzz/property/model checking. 
