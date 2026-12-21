# Vector batch performance and shared-frame transforms

Base: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5` (main at inspection).

## Scope and coordination

PR #974 already proposes AVX arithmetic and dense batched vector addition,
subtraction, dot, cross, length and unitization. Its inspected head
`cebb6c5cc277de722957664c43ed24af991c5fed` is 87 commits behind main;
Check 47781231699 failed formatting and skipped subsequent checks.
Do not duplicate those SIMD kernels. This change targets the additional
shared-frame point transformations, retaining the existing scalar operations,
and provides an independent graph fixture usable on main and on a future
integrated SIMD candidate. The engine hook is outside the generic matching loop;
the integration reviewer must nevertheless check overlapping engine changes.

For Longest matching, one point list (64+ elements) and singleton frame
inputs, prepare the frame(s) once and reserve output capacity once. Keep
the existing numerical operations, coordinate limits and per-point
cancellation. Other matching modes, varying frames, small/empty lists,
invalid values and insufficient budgets fall back to the original evaluator.
No new dependency, unsafe code, SIMD instruction, registration or public
Data Tree/port change is introduced here.

## Reproduce

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
cargo test --release --locked --test vector_batch_performance -- --ignored --nocapture
```

Run the same fixture on the base and candidate (copy only the independent
test file into the base checkout). Record both SHAs, OS, CPU, compiler,
median ns/item and base/candidate ratio on the same host. The 64/257/512
point branches stream at least 100k points per sample via fresh evaluators.
These are end-to-end graph timings, not isolated SIMD throughput. Do not
compare them to raw-array benchmark numbers or report a speedup before
the paired measurements have passed. No timing threshold is asserted.
The ordinary tests compare every result against the existing scalar
operation with bitwise checks, including all three item matching modes.

Local Rust tools were unavailable at authoring; compilation and timing
remain unverified until exact-head CI and the opt-in release benchmark run.
