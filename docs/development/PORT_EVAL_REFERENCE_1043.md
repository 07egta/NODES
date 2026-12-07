# #1043: legacy endpoint reference and migration handoff

## Review snapshot

Main inspected at `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd`.
The existing native engine proposal #1130 (head
`b8ec742fe7ef605ccd0a85798201c5ebc3ce3041`) was already open as a draft,
3 commits ahead and 23 behind this main snapshot. It supplies typed per-port
results, demand traversal, batched kernel calls, differential cache, cancellation
and a synthetic 10,000-node test. Do not implement a second native scheduler.
The existing #1042 model draft #1117 (head
`89f616751a333f7821b9327bc625e16cfc76fcd8`) exposes ordered
`PortGraph::wires`, `metadata`, `outputs`, and stable `PortRef`/ `PortId`.
#1119 is responsible for grouped component output kernels. #312, #867, #855,
#873 and #876 are merged. #838, #934 and #937 have separate engine scopes.

This increment changes only the **current** tagged evaluator's preprocessing
cancellation and public measurement/cache controls, plus a reference test.
It is independently applicable to main; it is not an alternative native engine
or canonical graph model. No persistent graph schema, node kinds, UI, or
individual geometry algorithms change.

## Reference measurement

The test uses the real tagged PortProject codec and PortEvaluator, not mock
nodes or mock output values. 2,000 Point producers and 8,000 Add consumers
produce 10,000 authored nodes and 8,000 saved wires. The legacy lowering adds
4,000 shared transient X/Z projections (14,000 total runtime nodes, within the
current 16,384 node limit). The fixture is decoded before the timed region.
Every numeric output and tree path is checked against independent arithmetic,
and full cold outputs must agree for worker caps 1 and 4.

The measurement includes lowering, validation and evaluation, excluding
fixture setup and assertions. Wall-clock duration is emitted for cold, warm
and one-X-parameter edit. One-shot cancellation during preprocessing must not
publish partial results, and the prior cache must remain reusable. Explicit
cache clear must produce a cold result while retaining the worker cap.

| Scenario | Expected legacy computed | Expected legacy cache hits |
| --- | ---: | ---: |
| Cold | 14000 | 0 |
| Warm, unchanged | 0 | 14000 |
| One X edit | 5 | 13995 |

The two projections of the edited point are still separately computed by the
legacy engine. An unchanged Z result preserves its revision and both Z
consumers remain cached. These are test assertions, not observed timings or
native performance claims. Worker cap is not an observed number of workers.

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
cargo test --release --locked --test port_eval_reference_1043 -- --nocapture --test-threads=1
```

## Native integration review

The canonical adapter should project `PortGraph::metadata()` and
`PortGraph::wires()` into #1130's ephemeral `Plan`, index ordered incoming
wires once (the existing test adapter in #1130 scans all wires per output),
preserve each input's authored sequence and use `PortGraph::outputs` for
sparse declarations. Do not reconstruct a second writable graph. A runtime
revision provider must cover exact parameter bits, baked content, script and
cluster/external state. Hidden remote dependencies and cluster policies must
be supplied explicitly; they must not silently disappear. Use #1119's grouped
kernel interface rather than copying individual geometry algorithms.

Before full #1043 acceptance:
- Integrate #1117 and #1130 with #1119; cover actual canonical fan-in and
  independently demanded ports, including Dispatch errors and recovery.
- Validate the cache namespace, non-deterministic/timeout errors (legacy
  Evaluator already avoids caching its timeout marker), and cancellation
  before transactional publication. The native Kernel trait needs a policy
  for non-cacheable results if volatile kernels are admitted.
- Review scoped worker creation failure handling: #1130 uses scope.spawn
  whereas the current main engine uses Builder::spawn_scoped with fallback.
- Compare the actual reference fixture with the integrated native evaluator;
  report equivalent results, elapsed timings and actual native kernel calls.
  Keep the legacy and native counts distinct because transient projection
  nodes are not authored native nodes.
- Verify exact-head Linux/Windows CI. No local cargo/rustc/rustfmt or direct
  GitHub checkout was available for this increment; no actual timings,
  successful compilation, or test passes are asserted.

Keep #1043 open until the native integration and actual tests pass.
