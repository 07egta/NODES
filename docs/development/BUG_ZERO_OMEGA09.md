# BUG ZERO Ω09 — randomized quality gates

Base: f6852d1e98923d9549c369d75bfdf59ab95ed8cd (main).

## Scope and coordination

- Reuse `tests/robustness_tests.rs` (all-node hostile inputs and seeded graphs) and `solidcraft_kernel::fuzz` (Boolean identities). Do not duplicate existing regression coverage.
- Add stateful graph/history and incremental-vs-cold evaluation properties, independent exact integer orientation checks and parser byte fuzzing with a separate development-only cargo-fuzz workspace.
- Run bounded deterministic checks on the normal CI path, separate long campaigns with replay and artifact retention. Keep existing application dependencies, saved formats and shared CI workflow unchanged where possible.
- Related PR #194 addresses malformed ASCII STL and failed placement. This QA work does not overwrite that implementation.

## Verification record

Repository and relevant APIs inspected through GitHub. Local clone failed (DNS unavailable); no Cargo toolchain found on PATH. No local Rust build or fuzz execution claimed. CI results and any confirmed failures must be recorded against the actual commit. No production defect confirmed yet. AI: ChatGPT; no independent subagents available in this session.

## Failure handling

Record target, commit, seed or exact input, command and invariant. Preserve the original artifact; minimize only a copy. Add a focused regression to the appropriate existing test file before closing a confirmed defect. Do not silently discard invalid-input panics or replace failed checks with success.
