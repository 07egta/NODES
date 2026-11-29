# Scalar Expression IR — OPEN SOURCE EVOLUTION Ω10
Issue #262, initial stage. Base: `220d0c30b52ae1900881662f07766599eca42dcd`.

## Design and scope

The existing Expression node compiles a bounded pure scalar expression once per evaluation and reuses its ordered register program across matched items. No Cargo dependencies or persisted format changes. The reference parser and AST evaluator remain available; both execution paths share the same checked arithmetic. The IR has instructions for bit-exact constants, inputs, unary negation, ordered binary operators and fixed-arity calls. Successful all-constant subtrees fold to a literal; failing ones remain executable so first-error order is preserved. Structural CSE interns identical instructions without reordering operands. The parser caps the expression size, and evaluation uses a fixed-size register array with no allocation on successful execution.

This is a scalar expression compiler, not a whole-graph optimizer. No reassociation, approximate arithmetic, general algebraic identities, GPU/JIT, arbitrary user code, or WASM are introduced. Preserve signed zero, overflow errors, domain diagnostics and unused-variable behavior. Do not move CSE across nodes, tree matching, side effects or diagnostics without a separate proof and tests. Results are not claimed bit-identical across different OS/libm implementations.

## OSS decision

The user requested investigation of egg, Graphite, Salsa and Wasmtime among other assets. No upstream code is copied or dependency added in this change. A bounded native IR is a small prerequisite to evaluating equality saturation or JIT. E-graph rules must be guarded by IEEE-754 and diagnostic semantics (e.g. x*0 and (x+1)-1 are not universally safe). Wasmtime/Cranelift require a separate license, feature, resource limit, isolation and binary-size audit before adoption. Reuse existing evaluator and SolidCraft infrastructure instead of duplicating entire kernels.

## Verification

Added differential tests comparing exact f64 bits or error strings against the reference AST, deterministic generated input coverage, bounds tests and an ignored paired benchmark. Existing tests/expression_functions.rs includes graph evaluation and persistence coverage and will exercise the new engine path. The execution environment had no Rust toolchain or direct GitHub network access; local fmt, clippy, tests and benchmarks have **not** run. Require Linux and Windows Check CI on the exact PR candidate. Manual benchmark:

```sh
cargo test --locked --test expression_ir -- --ignored --nocapture --test-threads=1
```

No speedup claimed until measured. If IR compile overhead dominates small trees or fixed-array setup regresses simple expressions, measure before enabling additional optimizations; consider a size-aware fallback to the reference AST. Follow-up: graph-level typed values and operation effect contracts, then benchmark against existing cache; e-graph/JIT and sandbox SDK are separate milestones.
