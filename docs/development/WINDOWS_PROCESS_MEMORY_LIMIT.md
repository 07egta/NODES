# Windows process-memory limit audit

Base: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.

## Scope and reproducibility

This is an opt-in test of existing project-open and mesh-import boundaries under
a genuine OS-enforced **per-process committed memory** limit. It is not a
simulation of installed RAM, free physical memory, VRAM, system-wide pressure,
or paging on a physical 16 GiB laptop.

On 64-bit Windows, from the checkout being reviewed:

```powershell
python scripts/windows_process_memory_fixture.py --sha (git rev-parse HEAD) --report "$env:TEMP/nodes-memory-limit.json"
```

The supervisor builds the existing desktop binary's Rust test harness outside
the limit, selects its test executable from Cargo's JSON artifact messages,
creates an isolated Job Object with a 512 MiB process commit cap, queries the
installed limit, assigns the child, and only then creates the gate file.
The child is the sole constrained process; no physical host exhaustion or
system-wide allocation stress is attempted. A failure to assign the Job Object
(including incompatible runner job policy) is a failed test, not a skip.
The child has a 30-second gate timeout and the supervisor enforces a 120-second
workload timeout. Local settings and recovery use a temporary LOCALAPPDATA.
The test is ignored in ordinary cargo test invocations; invoke the supervisor
rather than running the test directly.

## Fixture contract

| Probe | Existing boundary / expected observable |
| --- | --- |
| 768 MiB fallible reservation above 512 MiB cap | Rust try_reserve_exact returns Err; independent control, not production allocator changes |
| 64 MiB committed ballast | Held throughout the subsequent operations; no 16 GiB allocation |
| Native project 8 MiB + 1 byte | Existing post-confirmation open operation rejects it, sets Japanese error toast, preserves project, path, selection, revision and dirty state |
| OBJ file 64 MiB + 1 byte | Existing import node returns Japanese size-limit error; app error-line formatter exposes it; unrelated number remains available |
| Corrected small OBJ | Same evaluator retries successfully, unrelated edited number stays 42, original saved bytes stay unchanged, edited project can be saved and reloaded at a new path |

The file lengths are set on temporary files rather than filling RAM with input
payloads. The open operation invokes the real post-confirmation boundary
directly with a headless egui context; it does not test the confirmation dialog,
painted toast, interactive viewport, or asynchronous worker scheduling.
The import error is from the real evaluator and error-line formatting, not
a screenshot or worker-dispatch test.

CI checks out the exact PR head (not its synthetic merge commit) and uploads
a JSON receipt with requested/checkout SHA, observed commit limit, peak process
commit bytes, subprocess exit status, stdout, and completed markers. Any
missing marker, wrong SHA, nonzero test status, or missing/invalid peak fails
the test. The ordinary Check workflow is separate and may use the synthetic
merge commit; its evidence must be identified accordingly.

## Overlap and limitations

- #1561: bounded fault injection and soak; this uses a real Windows Job Object
  rather than simulated exhaustion or a long-duration workload.
- #1529: evaluator scratch and Data Tree memory; no shared memory/cache changes.
- #1209: native decoder bounds; no native decoder or save codec changes.
- #1674: short UI resource ownership and counters; this checks explicit memory
  admission and document preservation, not leak/handle counters.
- #102: existing mesh import limit; this checks the unchanged limit through the
  app's error boundary under a process cap, without repeating parser internals.

Python is solely a developer supervisor for native Win32 Job Object calls and
Cargo artifact selection. The product and application tests remain Rust; no
new dependency, runtime language, allocator, recovery system, cache, or codec
is introduced. A Rust supervisor would require additional platform bindings or
test-only unsafe FFI in the application tree.

The fallible reservation is deliberately separate from the production input
calls. The oversized inputs are expected to hit existing admission limits
rather than exhaust the allocator. An infallible allocation elsewhere can
still abort the process; the fixture does not demonstrate universal recovery
from true allocation failure, preservation after a process abort, physical
laptop behaviour, or a UI screenshot. These require separate evidence and
are not marked successful here.

Local environment lacks Rust/Cargo and Windows; Git transport DNS also fails.
Source-level review only locally. Exact-head CI evidence must be recorded in
the Draft PR before treating the fixture as passed. Do not merge.
