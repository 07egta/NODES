# Dense matrix operation contracts

Base inspected: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`.

The existing NODES representation is a row-major list of finite numbers per
branch, with explicit dimensions, not a native typed matrix or automatic
shape inference. Scalar dimension ports retain the existing FirstItem contract.
This is not a claim of GH native matrix or file-format equivalence.

| Operation | Base | Candidate | Shape contract |
| --- | --- | --- | --- |
| Addition | No dedicated node | MatrixAdd | common rows and cols, 1..64 each; both lengths must equal rows*cols |
| Multiplication | MatrixMultiply | unchanged | A rows*inner, B inner*cols, 1..64 |
| Transpose | MatrixTranspose | unchanged | rows*cols, 1..64; output shape cols*rows |
| Determinant | No dedicated node | MatrixDeterminant | size*size, 1..32; one number |
| Inverse | MatrixInverse | unchanged | size*size, 1..32; existing relative pivot threshold |
| Solve | LinearSolve | unchanged | size*size and size RHS values, 1..32; existing relative pivot threshold |

A flat list cannot prove its original shape when different dimensions have the
same product. No implicit reshaping, broadcasting within a matrix, pseudoinverse,
or least-squares semantics is added. The existing branch matching remains intact.

Determinant uses partial pivoting, reversible power-of-two row scaling, and
a separate magnitude/exponent product. Exact computed zero pivots return zero.
Unlike inverse/solve it does not declare a small nonzero pivot singular merely
because of a relative tolerance. Numerically rank-deficient cases can have
rounding residuals; a zero or small result is not an exact rank certificate.
Unrepresentable nonzero final results and detected unsafe elimination
intermediates are errors; no promise of arbitrary-condition accuracy is made.

## Coordination

Open #974 (AVX and shared maths batches), #871 (vector/triangle), #1233
(domain decomposition), #1187 (list scans), #722 (other numerical boundaries),
#999 and #979 (Transform), and #1173 (scientific nodes) were inspected.
The actual #974/#871/#1233 patches do not edit the matrix operations.
The append-only NodeKind registry locations are also touched by #999/#1173:
integration may require reconciling those append lists, but no dependency
on their unmerged code is introduced. No Transform, SIMD, GPU, evaluation
scheduler, shared numeric validation, dependency or CI workflow change.

## Verification

Seven integration tests in `tests/matrix_operation_contracts.rs` use literal
oracles, invalid input, extreme determinant products, cancellation, registry
and actual Evaluator routing. Existing inverse/solve regression tests remain.
The fixed-size maths spec inventory increments by two.

Run on the exact candidate checkout:

    cargo fmt --all -- --check
    cargo check --all-targets --locked
    cargo clippy --all-targets --locked -- -D warnings
    cargo test --locked --test matrix_operation_contracts
    cargo test --locked --test linear_algebra_regressions
    cargo test --all-targets --locked

Local Rust toolchain and network checkout were unavailable; no local build,
format, Clippy or Rust execution is claimed. GitHub Check is the verification
gate and its actual run and checked-out SHA must be recorded separately.
