# Editor lifecycle stress fixture

This **opt-in, bounded** headless fixture covers a different path than draft PR #1561's resilience/fault-injection soak. It does not copy or modify #1561's supervisor, workflow, fault injection, or 24-hour claim.

## Scope
- Alternate **three committed real .morph projects** per cycle, loading each afresh.
- Evaluate the loaded graph, create a geometric Point node, re-evaluate, Undo and Redo creation, evaluate again, delete the Point node, evaluate, Undo/Redo deletion, and save/reload the resulting original document.
- Verify every node result is successful, Undo/Redo restores the precise project, and saved content round-trips; release History per project and remove the isolated temporary workspace at completion.
- Emit cycle/elapsed-time checkpoints, including the example chosen. A panic, test process crash, save error, or incorrect result fails the fixture.
- The test intentionally has **no RSS threshold**: OS allocator RSS may remain high despite freed objects; a growth trend cannot be inferred from Rust value counts. For process RSS/peak RSS, handle/FD sampling, and crash reporting, use #1561's independent Python supervisor when its branch has been integrated, or an equivalent external OS monitor. Avoid claiming the two unmerged tests ran together.

## Reproduction
```sh
NODES_LIFECYCLE_CYCLES=128 cargo test --locked --test editor_lifecycle_soak -- --ignored --nocapture --test-threads=1
```
PowerShell:
```powershell
$env:NODES_LIFECYCLE_CYCLES = '128'
cargo test --locked --test editor_lifecycle_soak -- --ignored --nocapture --test-threads=1
```
Optional extended run: set cycles to 10000, record real wall-clock duration, hardware/OS, source SHA, process RSS/peak RSS at a fixed sampling interval, OS handles or FDs, crash/exit code, and whether the private test files are removed. The fixture caps cycles at 100000. Do not mistake cycle count for a 24-hour run.

## Expected vs measured
| Signal | Expected/instrumented | Actual result |
| --- | --- | --- |
| Three project examples | 04.morph, 01.morph, 02.morph | **Not executed locally** |
| Create/delete geometry | One Point per cycle, four graph evaluations (loaded, created, restored creation, deleted) | **Not executed locally** |
| Undo/Redo | Each creation and deletion checked | **Not executed locally** |
| Saved work | Save and reload once per cycle | **Not executed locally** |
| Resource release | History explicitly cleared; temporary files removed | **Runtime memory release / RSS not measured** |
| Crash and memory growth | Nonzero test exit on failure; external RSS sampler needed | **Extended soak not run** |
| GPU/viewport | Out of scope for headless fixture | **Not measured** |

This test exercises model, evaluator, persistence, and history public APIs. It is **not** interactive desktop input automation; UI resource ownership, GPU resource release, and a full day of Windows use remain independently unverified. No production code, serialization schema, evaluator cache, codec, renderer, or optimization work is included.

## Finding template
On failure record source SHA, OS, CPU/RAM/GPU, exact command/seed/cycle, sample line, test panic or exit code, RSS baseline/peak/final, handle/FD trend, and whether the same cycle reproduces on a fresh process. If missing, write **not measured** instead of inferring a leak.

Related existing work: [#1561](https://github.com/07egta/NODES/pull/1561) (24h resilience/fault injection), [#1674](https://github.com/07egta/NODES/pull/1674) (short Windows UI ownership fixture). This PR changes neither.
