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


## Initial upstream licensing inventory

The following is a repository-level screening based on each upstream's GitHub API repository metadata, not a file-level or transitive dependency clearance. The SPDX label may represent only one of multiple available licenses. No third-party code is imported by this PR. Inspect pinned revision, actual LICENSE/NOTICE files, crate manifests, nested files and dependencies before adoption; retain required notices. All upstreams were reported non-archived during this inspection.

| Upstream | GitHub SPDX label | Language | Decision for this PR |
| --- | --- | --- | --- |
| [Graphite](https://github.com/GraphiteEditor/Graphite) | Apache-2.0 | Rust | Study typed graph architecture; no code imported |
| [Salsa](https://github.com/salsa-rs/salsa) | Apache-2.0 | Rust | Compare against existing semantic cache before adopting |
| [Manifold](https://github.com/elalish/manifold) | Apache-2.0 | C++ | Separate robust mesh comparison and Rust feasibility |
| [Curvo](https://github.com/mattatz/curvo) | MIT | Rust | Compare precision/operations with existing SolidCraft NURBS |
| [Rapier](https://github.com/dimforge/rapier) | Apache-2.0 | Rust | Separate rigid-body validation and dependency audit |
| [Parry](https://github.com/dimforge/parry) | Apache-2.0 | Rust | Separate collision/BVH validation |
| [iOverlay](https://github.com/iShape-Rust/iOverlay) | Apache-2.0 | Rust | Candidate for planar Boolean validation |
| [Spade](https://github.com/Stoeoef/spade) | Apache-2.0 | Rust | Candidate for triangulation validation |
| [Fidget](https://github.com/mkeeter/fidget) | MPL-2.0 | Rust | Hold: file-level copyleft, not a permissive MIT/Apache-only grant; require policy clearance or independent implementation |
| [argmin](https://github.com/argmin-rs/argmin) | Apache-2.0 | Rust | Candidate for bounded optimization nodes |
| [egg](https://github.com/egraphs-good/egg) | MIT | Rust | Separate experimental equality-saturation stage after numerical rewrite proofs |
| [Wasmtime](https://github.com/bytecodealliance/wasmtime) | Apache-2.0 (metadata) | Rust | Separate actual license/LLVM exception, sandbox and feature audit |
| [Monstertruck](https://github.com/virtualritz/monstertruck) | Apache-2.0 | Rust | Compare against vendored Truck/SolidCraft before adding another kernel |
| [solidcore](https://github.com/tangency-labs/solidcore) | Apache-2.0 | Rust | Compare scoped B-rep operations and provenance |
| [usd-brep](https://github.com/NVIDIA-Omniverse/usd-brep) | Apache-2.0 | C++ | Research Rust-first interoperability; check upstream and nested SMLib notices |

NODES already has a dependency audit script executed by Linux Check CI (cargo metadata --locked and scripts/audit_dependencies.py). Keep that gate, and do not confuse a repository SPDX label with the full dependency tree's license obligations. This inventory is a first pass; no source-level review, integration or benchmark of the listed projects has been completed by this PR.
