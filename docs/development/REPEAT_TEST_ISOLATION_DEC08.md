# Repeat test isolation audit (2026-12-08)

## Baseline and overlap

Inspected main: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`. Push Check run
[47923847914](https://github.com/07egta/NODES/actions/runs/47923847914) reports
success on Linux and Windows, but is not a repeat campaign. Cancelled attempts
are not evidence of success. Local Rust execution was unavailable (no cargo/rustc
in the execution environment; direct GitHub DNS failed). No intermittent Rust
failure has yet been reproduced. Do not interpret this document as a measured
pass or count of flakes.

Searches for open PRs with flaky, deterministic, seed, test isolation, repeat
test, and affected file names were performed. Related changed files inspected:
#1141 modifies robustness_tests.rs; #1202 modifies cli_workflows.rs;
#918 and #848 modify export_3dm_tests.rs; #1213 modifies persistence_tests.rs;
#872 is a quality CLI/geometry oracle; #983 is performance; #1103 is integration
CI coordination; #1197 is compute selection. Those files/branches are left alone.
Search is not an exhaustive per-file comparison of every open PR.

## Static findings and scope

- STL export fixture directories used PID/serial names and either adopted stale
  directories with create_dir_all or failed on stale existing directories with
  create_dir. Both now atomically claim a new empty directory and skip only
  AlreadyExists. The test-only regression precreates a stale sentinel, exercises
  independent concurrent allocators, checks uniqueness/emptiness and verifies
  cleanup does not touch the stale directory. No product code is edited.
- robustness_tests.rs has wall-clock guards at 60 and 120 seconds and a PID-only
  fuzz directory. Its existing deterministic xorshift seed inputs are 1..=4,
  initialized via 0x9E3779B97F4A7C15 XOR seed. Leave changes to #1141.
- cli_workflows.rs uses a wall-clock-based temp name and a Unix FIFO watchdog
  of 2 seconds. A slow host can affect the latter; retain the regression guard
  and leave changes to its owner rather than lengthening it blindly.
- export_3dm_tests.rs uses PID/serial and create_dir_all; leave to #918/#848.
- node_timing_tests.rs uses relative timing invariants rather than an absolute
  performance threshold; diagnostics_cancellation.rs counts callbacks. Include
  both in repeat coverage; no failure is asserted from source inspection alone.

## Reproduction

At a clean checkout with the repository's pinned Rust toolchain, from root:

    python scripts/repeat_test_isolation.py --self-test
    python scripts/repeat_test_isolation.py --expected-sha <full-checkout-sha> --output <new-output-directory> --seed 20261208 --repeat 2 --threads 1 4

Default: six existing integration targets, 2 rounds x 2 thread counts = 24
planned invocations per OS. For wider coverage use --all-integration (all root
tests/*.rs targets; not workspace unit tests), or --targets TARGET [...]. Each
invocation uses stable libtest with controlled thread counts; the seed randomizes
target/thread invocation order, not Rust's intra-process scheduling, test RNG,
or the wall clock. A single campaign temp root is isolated from other campaigns
but shared across its rounds. No test is retried into green, ignored, or removed
by this change. Existing ignored tests are counted, not represented as passes.
Raw logs and per-invocation records include result, elapsed time, test names,
leftover temp entries, and exact source SHA/compiler. Only a complete campaign
with nonzero executed passing tests and no failures/incomplete runs is green.
A mixed ok/FAILED result for the same target and test is a flake candidate,
not proof of a particular cause. Compile errors, zero runs, cancellation and
missing summaries are not passes. No claim is made that identical seeds
reproduce thread interleavings or that ignored/unit tests were exercised.

The standalone path-filtered CI workflow uses exact PR head checkout on Windows
and Linux; its artifacts are the actual repeat evidence. The standard Check
workflow remains unchanged. Do not merge this draft until exact-head evidence
has been reviewed. No repeat counts were available at authoring time.
