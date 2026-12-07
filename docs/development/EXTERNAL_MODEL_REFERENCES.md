# External model references (Refs #1056)

Scope: session-level, read-only external geometry references; no change to block
definitions, layer management, parsers, cloud sync, project schema or graph evaluation.
A link owns its path and last successful snapshot, not local editable geometry.
Resolve relative paths against the containing document, never the process working
directory. Explicit nested links must be checked against ancestor file identities.
Missing, changed, failed and cancelled loads must never silently replace a good
snapshot. An old snapshot is not proof that the source is current.

Initial implementation uses the existing bounded mesh import API. Other exact
formats must not be silently downgraded. Native project link discovery, persistence
and viewport/command integration are follow-up work; the runtime API does not
evaluate foreign project graphs or interpret arbitrary file references.

Validation: add deterministic regressions for relative resolution, changed and
missing files, failed/cancelled reload, nested cycles and local-copy isolation.
Run fmt/check/strict Clippy/test in CI; this session has no local Rust toolchain.
