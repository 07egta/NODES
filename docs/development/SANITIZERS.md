# Sanitizer audit (#1392)

## Purpose

The sanitizer workflow is a development-only quality gate. It does not add a
runtime dependency to NODES, change the normal Windows release toolchain, or
claim that a clean run proves the application memory-safe.

The workflow runs three independent jobs on the same GitHub commit:

- AddressSanitizer (ASan): heap/stack/global out-of-bounds accesses, use-after-free,
  use-after-return/scope, invalid or double free.
- LeakSanitizer (LSan): process-exit leak detection.
- ThreadSanitizer (TSan): data races in instrumented concurrent code.

ASan leak detection is disabled in the ASan job so leak results remain a
separate, explicit LSan result. The workflow has no sanitizer suppressions.

## Rust toolchain and documented target support

Rust's sanitizer flags are unstable compiler options and require a Nightly
toolchain. The workflow pins `nightly-2026-12-07`, installs `rust-src`, rebuilds
the target standard library with `-Zbuild-std` for ASan and TSan, and records the
exact compiler version and source SHA in the evidence artifact. LSan does not
require rebuilding the standard library.

The support list below follows the Rust Unstable Book's sanitizer page. It is
the documented Rust target support list, not a claim about every Clang/MSVC
combination.

| Sanitizer | Documented Rust targets |
| --- | --- |
| ASan | `aarch64-apple-darwin`, `aarch64-unknown-fuchsia`, `aarch64-unknown-linux-gnu`, `x86_64-apple-darwin`, `x86_64-unknown-fuchsia`, `x86_64-unknown-freebsd`, `x86_64-unknown-linux-gnu` |
| LSan | `aarch64-unknown-linux-gnu`, `x86_64-apple-darwin`, `x86_64-unknown-linux-gnu` |
| TSan | `aarch64-apple-darwin`, `aarch64-unknown-linux-gnu`, `x86_64-apple-darwin`, `x86_64-unknown-freebsd`, `x86_64-unknown-linux-gnu` |
| MSan | `aarch64-unknown-linux-gnu`, `x86_64-unknown-freebsd`, `x86_64-unknown-linux-gnu` |

The initial required runner is `ubuntu-24.04` with
`x86_64-unknown-linux-gnu`, which is documented for all three required
sanitizers. Windows MSVC is not in the Rust sanitizer target lists above.
Therefore the workflow does **not** run ASan/LSan/TSan on Windows and does not
report those checks as passed there. The ordinary Windows Check workflow remains
the Windows build/test gate.

macOS x86_64 and Linux aarch64 are documented alternatives, but are not part of
this initial CI matrix. They must be added as explicit jobs before claiming
coverage on those platforms.

## Mixed Rust/C/C++ instrumentation

The NODES workspace is Rust-first and includes native dependencies. The
sanitizer job:

- uses Clang/Clang++ for native build steps through `CC`, `CXX`, `CFLAGS`,
  and `CXXFLAGS`;
- uses `-Zexternal-clangrt` and Clang++ as the target linker so the
  instrumented native objects and Rust code use the Clang sanitizer runtime;
- passes `--target x86_64-unknown-linux-gnu` to Cargo so sanitizer rustflags
  apply to target crates rather than host build scripts and procedural macros;
- rebuilds the Rust target standard library with `-Zbuild-std` for ASan and TSan;
  the LSan job omits this unnecessary rebuild;
- uses a separate target directory for each sanitizer to prevent reuse of
  artifacts built with different instrumentation.

The C/C++ environment flags instrument native dependencies that honor those
flags. Prebuilt operating-system libraries and dependencies that ignore the
environment flags remain outside that instrumentation boundary. A successful
job is therefore evidence for the code that was actually rebuilt and executed,
not complete coverage of every binary dependency.

## Negative-control fixtures

Before running the workspace tests, each job compiles and executes two isolated
negative controls:

1. a Rust fixture with a deliberate heap overflow, leak, or data race;
2. a C++ fixture that triggers the same class of defect through a Rust FFI call.

The ASan job additionally performs a 128-bit SSE2 vector load beyond an
8-byte stack buffer. This is a negative control for vector-load instrumentation,
not a correctness test for every application SIMD algorithm.

A probe passes only when the process exits unsuccessfully **and** the expected
sanitizer diagnostic appears in its log. A compiler error, missing runtime,
unexpected memory mapping, plain crash, or missing diagnostic fails the job;
non-zero exit alone is not accepted as proof that the sanitizer works.

These fixtures deliberately contain undefined behavior or a deliberate leak.
They are not Cargo targets, are never linked into NODES, and must remain isolated
subprocesses.

After the negative controls, the workflow runs:

- ASan and TSan: `cargo test -Zbuild-std --target x86_64-unknown-linux-gnu --workspace --all-targets --locked -- --test-threads=1`.
- LSan: `cargo test --target x86_64-unknown-linux-gnu --workspace --all-targets --locked -- --test-threads=1` (no standard-library rebuild is required for leak detection).

These runs exercise the root package and workspace crates, including the
SolidCraft geometry/kernel/sketch tests and the workspace's parallel import
paths. Third-party crates excluded from the workspace do not automatically have
their own unit-test suites executed merely because they are dependencies; their
compiled code is instrumented when rebuilt and is exercised through NODES and
workspace tests that call it.

## License and CI cost

No sanitizer crate or runtime is added to `Cargo.toml` or `Cargo.lock`, and
no sanitizer runtime is shipped with the application. The compiler/runtime
tools are confined to GitHub-hosted development CI: Rust components use the
MIT/Apache-2.0 licensing model, while LLVM/Clang/compiler-rt use Apache-2.0
with the LLVM exception. The workflow actions are pinned to immutable commit
SHAs.

The workflow runs three sanitizer variants sequentially (`max-parallel: 1`),
with two build workers per job and a 120-minute hard timeout per variant.
Separate target directories prevent incompatible instrumentation artifacts
from being reused. There is intentionally no shared Cargo build cache in this
initial version; this trades additional CI time for isolation and simpler
evidence. The workflow is limited to source, dependency, test, and sanitizer
documentation changes rather than every documentation-only change.

## Concrete workspace coverage

The workspace test run includes root integration tests such as
`tests/rhino9_codec_compat.rs`, SolidCraft geometry/kernel/sketch unit and
integration targets, and code that exercises the workspace's Rayon-backed
kernel paths. The root package depends on `manifold-rust` and the vendored
Rhino codec; their target code is rebuilt under the selected sanitizer where
Cargo and their native build scripts permit it. The C++ negative control
separately proves that a sanitizer diagnostic crosses an actual C++ to Rust
FFI call.

The `vendor` directory is excluded from the Cargo workspace. Therefore its
standalone unit-test suites are not automatically executed by
`cargo test --workspace`; the codec is exercised through NODES integration
tests, and the vendored kernel stack through SolidCraft/NODES tests. This is a
known coverage boundary, not a passing result for every vendored unit test.

## Known limitations

- TSan must observe the synchronization operations used by the program. Rust's
  documented TSan support does not cover `std::sync::atomic::fence` or
  synchronization implemented with inline assembly. TSan is a data-race detector,
  not a deadlock or all-interleavings proof; #1390 / PR #1530 provides a separate
  bounded concurrency model. A clean TSan run is not a proof that every possible
  race is absent.
- MSan is not enabled in this workflow. It requires all program code to be
  instrumented, including the standard library and C/C++ dependencies. Until
  the complete native dependency graph is verified as instrumented, running it
  against a partially instrumented binary risks misleading reports.
- Rust's documented sanitizer list does not include an `undefined` sanitizer
  mode. Native-only UBSan may be evaluated separately; it must not be described
  as Rust workspace UBSan coverage.
- The SIMD negative control verifies vector-load instrumentation only; it does
  not prove every application SIMD algorithm correct. GPU kernels, hardware
  races, GUI behavior, and
  physical-device behavior require their own tests. Sanitizers do not replace
  numerical/property tests, fuzzing, Miri, or Windows integration tests.
- The workflow's artifact records the tested SHA, compiler versions, probe
  logs, and workspace test log. A queued, skipped, unsupported, or unexecuted
  check is not a pass.

## References

- Rust Unstable Book, sanitizer flags and supported targets:
  https://doc.rust-lang.org/unstable-book/compiler-flags/sanitizer.html
- Rust Compiler Development Guide, sanitizer implementation:
  https://rustc-dev-guide.rust-lang.org/sanitizers.html
