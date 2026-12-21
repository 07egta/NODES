# Point Report process-boundary audit

This is a test-only stacked follow-up to #1599 (SDK parent #1107).
Inspected main: 54b8034b38e25038460ccc14e0ae30952ddf6565.
Pinned parent: 7a7f413054c5878d811be7ca16613966b73a0bb0.

The existing Point Report sample and in-process contract tests are unchanged.
The supplemental Python standard-library harness launches the real standalone
Rust example with raw stdin bytes and observes exit status, stdout and stderr.
It distinguishes three outcomes:

- Valid evaluation: successful exit and one correlated JSON response.
- Valid request with arithmetic overflow: successful process exit and one
  correlated structured evaluation error, with no partial outputs.
- Invalid invocation, framing, identity, type/access or byte length: nonzero
  exit, diagnostic stderr, and empty stdout. No assertion about Debug wording.

Additional boundary cases cover exactly 1 MiB versus one byte over (including
trailing whitespace), invalid UTF-8, truncated/concatenated messages, unknown
arguments, and the unsigned 32-bit request-ID upper bound. A new invocation
after overflow checks normal results, not persistent process recovery.
Independent literal inputs and results do not use the parent golden fixture.

Run:

    cargo build --manifest-path sdk/rust/Cargo.toml --target-dir sdk/rust/target --example multi_output_report
    python3 scripts/test_sdk_point_report_process.py sdk/rust/target/debug/examples/multi_output_report

On Windows use python and append .exe to the executable path.

The dedicated Linux/Windows workflow verifies the candidate checkout SHA
before build and test. The parent SDK's standalone workspace has no committed
lockfile; this does not establish reproducible dependency resolution.
No SDK source, ABI, public port types, host registration, evaluator, save codec,
parent sample or existing workflow is changed. String payloads and native GUI
registration remain unsupported; no claim of full text/geometry parity or
persistent host isolation. Local Rust execution is not available; inspect
exact-head CI before integration. Keep Draft; do not merge.
