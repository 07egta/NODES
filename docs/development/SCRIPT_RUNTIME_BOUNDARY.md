# Script node runtime boundary — 2026-12-07

Base: `b6adb9e7688104acc1971ac87c617ca8b9fc0699`. Scope: script runtime and focused regression tests; no graph model/evaluation, native SDK, AI API, WGSL, structured loops, or persistence changes.

## Runtime choice

Rhai 1.27.0 is already pinned, with `no_module`, `no_time`, `no_custom_syntax` and checked execution. Retain it and existing source compatibility rather than add an external interpreter. Rhai's operation limit and progress hook are useful but native calls can consume more work than an operation count represents.

- Rhai: embedded source, existing CAD bindings, operation/data limits and progress hook; in-process, not an OS isolation boundary. [Limits](https://rhai.rs/book/safety/max-operations.html), [progress](https://rhai.rs/book/safety/progress.html).
- Wasmi: lightweight Rust WebAssembly interpreter, fuel metering; a separate ABI, module validator, memory/store limits and host-call budget would be needed. No automatic source translation. [Wasmi](https://docs.rs/crate/wasmi/latest), [fuel](https://docs.rs/wasmi/latest/wasmi/struct.Config.html).
- Wasmtime: alternative WebAssembly runtime with fuel/epoch interruption and store limits; JIT/compilation and footprint must be measured; never grant WASI by default. [Interrupting execution](https://docs.wasmtime.dev/examples-interrupting-wasm.html). Not added.
- Python/native dynamic libraries: external runtime/process or native privileges make them unsuitable for this default environment.

No dependency or license change. No comparative performance measurements.

## Input and output contract

Existing `a`–`d` behavior: one value is scalar, empty/multiple values are arrays. Existing `g` is unit when disconnected; one geometry is a scalar, multiple geometries are arrays. Flattening retains existing sorted branch traversal; curves remain sampled point arrays (closed flag and exact geometry are not retained). Unsupported exact geometry and G-code are rejected, not silently cast. Invalid and oversized inputs fail before copying to interpreter.

Legacy scalar/list result still goes to branch {0}. New explicit form:

```rhai
#{outputs: [a + b, [a, b, c], point(a, b, c), []]}
```

The result is one Data Tree with branches {0}, {1}, {2}, {3}. Empty branch is preserved. At most 256 result branches; values remain numbers, points, meshes and their flat lists. Invalid members reject the entire result. Ordinary nested arrays remain invalid. These are **not separate physical graph output ports**; #202/#1042/#1043 own that contract. No saved project migration or AI API exposure.

## Resource boundaries

- Existing 8 KiB source, 200,000 operations, 16 call depth, expression depth 64/32, 4,096 byte strings, 1,000 map items, 16,384 array/item cap, 2-second cooperative deadline, 16 MiB helper stack.
- New limits: 256 live script variables, 128 scripted functions; four numerical input arrays individually bounded, curve expansion in g limited to 16,384 points, aggregate input logical weight <= 1,500,000.
- Native generated arrays and meshes share cumulative weight 1,500,000 (not bytes). Mesh transform/merge charge before allocation, validate incoming indices, and check stop/deadline while copying chunks. No new file/network/process capabilities. Fresh engine/scope per run.
- Deadline includes input validation, compile, eval, conversion and join; checks during native loops and before publication. Use the existing optimization timeout marker to avoid caching nondeterministic wall-clock failures. Cancellation is cooperative; no detached worker or force-kill.
- Output branch/item/weight checks; existing graph checked_tree still performs complete geometry validation. Error positions include line/column when Rhai supplies them.
- This is in-process defense-in-depth, **not** a hard process RSS ceiling or guaranteed kill-at-deadline. Rhai allocations, built-ins, scheduler stalls and native library bugs are not covered by an OS sandbox. Cross-platform bit-identical transcendental results are not guaranteed. A process-isolated executor would require separate work.

## Verification and follow-up

`cargo fmt --all -- --check`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --test script_runtime_boundary --locked`, `cargo test --test script_tests --locked`, `cargo test --test script_numeric_regressions --locked`, then required full Check on Linux/Windows.

Tests are authored but not executed locally (no Rust toolchain/network checkout in this session). CI and real Windows runtime unverified. Review formatting, compile, cancellation latency, resource pressure and legacy examples before merge. #267 (extension contracts), #202 (graph ports) remain open.
