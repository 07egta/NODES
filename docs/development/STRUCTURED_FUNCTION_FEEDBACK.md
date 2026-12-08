# Structured function feedback (Refs #1047, #1404, #260, #404)

This is an incremental stacked change on #1121 at `0966b6f98d931327789fa02cb75f44e7b4482c6d`, which itself depends on #1114. It does not modify those branches, or main. The exact main observed was `29305e2b9b9015ac1143966cab004438eed03623`.

## Contract

- Use the existing versioned FunctionLibrary and Cluster runner; no new NodeKind, evaluator, solver, persistence format, or transport.
- Each step invokes the function once for all declared named outputs. Input-to-output feedback is simultaneous, other arguments keep their original values/defaults; all state is call-local.
- Fixed count 1–1000. Optional post-update stop output is one finite numeric scalar; nonzero stops. Reaching the count with a false stop predicate is an error. No intermediate result is published on error/cancel/timeout.
- Maximum cooperative deadline 2 seconds, existing per-call 4096 internal-node visits, conservative total 65,536 internal-node visits, including nested occurrences. The deadline is not preemptive for a kernel which does not poll cancellation.
- Existing function snapshot validation rejects recursive/cyclic definitions and enforces nesting depth. Result is final outputs only, not a history or persistent state.
- Existing #1121 branch selection remains callable and lazy; this PR adds feedback rather than a second conditional or #667's canvas ClusterLoop. The one parent formatting correction comes from Check 47843283561 (Linux format failure, Windows skipped).

## Evidence and remaining limits

Run `cargo fmt --all -- --check`, `cargo check --all-targets --locked`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --test structured_function_loop --locked`, then full Check on the exact candidate.

Fixtures use independent arithmetic oracles for two instances of a shared nested Cluster, crossed feedback, stop/exhaustion, invalid inputs/limits, cancellation/deadline, and recursive snapshot rejection. Snapshot encode/decode is covered. Local Rust and direct Git access are unavailable; no local test pass is asserted.

Native secondary inner PortRef routing, native .morph multi-port persistence, graph-wire lazy branch, per-output failure isolation, demand subsets, integrated canvas loop and cancellation across the combined unmerged branches remain separate integration gates. The existing typed function contract is atomic across all declared outputs and currently supports only inner primary nodes. Do not close the broad issues; no evolutionary solver work.
