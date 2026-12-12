# Compute preflight: adapter inventory and restricted WGSL expressions

Refs #163, #164, #171, #172 (partial; not a completion claim).

Base: 29305e2b9b9015ac1143966cab004438eed03623. This is an isolated research example under the existing
opt-in DX12/Vulkan tool. No change to root Cargo files, GUI, renderer,
graph, kernel, existing scheduler, persistence, GPU buffer cache, or generation
algorithms. #885/#1193 own desktop buffer/transfer work; #1099 owns resident
admission; #1139 owns affine presets and cross-GPU receipts; #1197 owns the
execution selection matrix. No unmerged dependencies.

## Contract

- CPU-only path does not initialize a driver. Explicit inventory enumerates
  actual wgpu adapters, not a hard-coded GPU list. Before ranking, veto
  non-hardware-class/unsupported backend, missing compute flag and inadequate
  workgroup, dispatch, binding or storage limits. Emit a typed first veto for each rejected adapter. Adapter-reported capability
  is not physical attestation or successful device creation.
- On Windows prefer reported Intel (PCI vendor 0x8086) Arc-name integrated
  candidates, then Arc discrete, other Intel integrated, other integrated,
  then other discrete; DX12 wins ties on Windows and Vulkan elsewhere.
  Name matching uses an exact ASCII word token, not a substring, and is a hint, not certification. No device is opened or used.
  Existing compute_policy::choose remains authoritative: Auto without a
  measured matching profile stays CPU.
- User-supplied full WGSL modules are **never accepted or compiled**.
  Research-only, manually approved scalar expression grammar: a, b,
  decimal constants 0..1 (at most eight characters), binary + - *,
  parentheses; precedence and associativity are explicit.
  At most 256 ASCII source bytes, eight nested input parentheses,
  sixteen binary operations. Reject calls, arrays, comments, attributes,
  declarations, arbitrary indexing, control flow, division, special values,
  exponents and unapproved sources. Reconstruct canonical tokens before Naga.
- Fixed three storage bindings (two read-only and one writable), 64x1x1
  workgroup and array-length guards. Generated WGSL is parsed and validated
  by existing Naga 27 dev dependency with empty optional capabilities.
  No project loader, shader device compilation, dispatch, file/network access,
  or public node registration. Static validation is not a GPU sandbox.
- One-dimensional 1..262144 scalar count, 4 bytes per binding element,
  ceil(count/64) groups, four logical buffers including readback; total
  <= min(user budget, 8 MiB), at most 4 MiB under this count cap.
  Logical allocation excludes driver overhead, staging and other jobs.
  Future execution must separately require finite bounded inputs,
  CPU reference or explicit GPU-only semantics, checked device limits and
  aggregate memory, cancellation, watchdog/isolation and review. No claim
  that arbitrary WGSL is safe or that a driver can be preempted.

## Reproduce

From repository root:

```text
rustc --edition=2024 --test tools/gpu-compute/examples/compute_preflight/guard.rs -o /tmp/nodes-preflight-test
/tmp/nodes-preflight-test --nocapture
cargo test --manifest-path tools/gpu-compute/Cargo.toml --example compute_preflight -- --nocapture
cargo run --manifest-path tools/gpu-compute/Cargo.toml --example compute_preflight -- --cpu
cargo run --manifest-path tools/gpu-compute/Cargo.toml --example compute_preflight -- --validate-expression 65 "a + b * 0.5"
cargo run --manifest-path tools/gpu-compute/Cargo.toml --example compute_preflight -- --inventory 262144
```

On Windows use the same Cargo commands; for the standalone rustc test use a
local .exe path instead of /tmp. Inventory is manual opt-in only; perform
on a worker/process with OS-level timeout, and save output with exact commit,
OS, driver and backend. No GPU initialization in CPU-only CI. Naga static
validation and host-preflight timings do not measure shader performance.
The separate tools manifest intentionally has no tracked lock; record
resolved versions when reproducing.

Fixtures exhaust every 1..262144 count and its exact budget boundary, check typed adapter vetoes and the real no-profile CPU route, CPU/unsupported classes,
capability vetoes, deterministic ranking, spoofed Arc-name hints,
unapproved/malformed/overlong expressions, operation/depth limits, static
WGSL parsing/validation and five informational batches of 1000 valid+invalid
host preflights. No speed target is asserted. Physical Intel Arc, AMD,
NVIDIA, Metal, UI latency, power, memory, shader execution and real
CPU/GPU crossover remain unverified; Metal is not enabled in the tool.
Production scheduler integration and actual GPU-safe user node execution
remain open. No issue should be closed by this draft.
