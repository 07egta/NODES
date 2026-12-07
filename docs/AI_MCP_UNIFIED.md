# Unified local NODES MCP server (Issue #1031)

## Scope and provenance

- Audited main: b6adb9e7688104acc1971ac87c617ca8b9fc0699.
- #943 source c6d1cc75f2c4f5f970f23670b050ca753439bb19 provided the revision-bound workspace, stdio framing, permissions, tools and tests. Its Check job 146291314844 failed at rustfmt; 40 source and 2 test hunks were matched exactly against the original source and applied. Later changes need a fresh formatting check.
- #809 provides the nonmutating preview algorithm. Its draft-only nodes_catalog and nodes_inspect overlap agent_catalog and agent_graph; its nodes_preview is integrated as agent_preview with explicit workspace and revision. No second executable or alternative evaluation engine. #945's planner and nodes-cli remain separate.
- This PR is a consolidation candidate. Do not merge #809 and #943 independently as well; coordinate supersession with their authors. No previous PR or Issue has been closed.

## Protocol contract

| Revision | Start | Results |
| --- | --- | --- |
| 2026-07-28 | Per-request _meta; optional server/discover | resultType complete, serverInfo metadata, structuredContent and text |
| 2025-11-25, 2025-06-18 | initialize, notifications/initialized | Legacy response, structuredContent and text |
| 2025-03-26, 2024-11-05 | Same legacy handshake | Text JSON, no outputSchema or structuredContent |

MCP official references checked 2026-12-07:
- https://modelcontextprotocol.io/specification/2026-07-28/basic
- https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning
- https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/stdio
- https://modelcontextprotocol.io/specification/2026-07-28/basic/patterns/cancellation
- https://modelcontextprotocol.io/specification/2026-07-28/server/discover
- https://modelcontextprotocol.io/specification/2026-07-28/server/tools
- https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle
- https://opencode.ai/docs/mcp-servers (auto probes discover, legacy uses initialize, 2026-07-28 requires modern; local subprocess; keep pool disabled for per-project isolation).

## Running and verification

Build with cargo build --locked --bin nodes-agent. Run nodes-agent --empty (read-only workspace) or nodes-agent PROJECT.morph, optionally adding --allow-edit and/or --allow-export. Modern calls provide protocolVersion and clientCapabilities in params._meta. Call agent_status to get the process-local workspace handle; graph, node, preview, evaluation, errors, geometry, edits and export are revision-bound. agent_preview uses the same edit request schema as agent_edit but never commits. Startup permissions cannot be elevated through MCP. Source projects are never saved. No GUI, config generation, network listener, arbitrary code execution or new dependencies.

Each line is one JSON-RPC message, 1 MiB frame and response limits, with stderr-only audit logs. Oversized or unterminated input terminates the process. One active request per process; simultaneous requests receive a bounded busy error. Cancellation is cooperative, checked against the same request ID; completed mutations remain committed to the private graph only. A 5-second cooperative computation budget is not an OS hard deadline or memory sandbox. Closing stdin cancels active work where possible. Local workspace handles do not authorize cross-process access. Host pooling must remain disabled when workspaces must be isolated; sharing a process shares its workspace. JSON schema and typed Rust decoding cover the shipped tools, not arbitrary JSON Schema validation.

Run cargo fmt --all -- --check; cargo check --locked --workspace --all-targets; cargo clippy --locked --workspace --all-targets -- -D warnings; cargo test --locked --workspace --all-targets; cargo test --locked --test agent_mcp_protocol. Verify exact head in Linux and Windows Check. Existing tests cover transaction revisions, permission gates, time-budget and cancellation state; new subprocess cases cover legacy and modern response formats, isolation, preview rollback, malformed/unknown requests, and oversized input. Actual OpenCode auto/legacy/2026-07-28 connections and official conformance are still required. Do not mark compatible or close #1031 until results are recorded. No local Rust toolchain or OpenCode executable was available; this is unverified source, not a release.

## Dec 7 consolidation and CI repair follow-up

- Rebased by constructing a new tree on main db4e2d07ffa13e790e50d19e52a29ba082d2fdcd; the source is the existing #1120 head 09155fd1b0c3fce1edb5738e29d44847fe076d12, not a new server. #1122 was also audited and contributes the era-pinning and all-reader-exit cancellation approach. Select only this consolidated candidate (or port its fixes to one existing branch); do not merge #809/#943/#1120/#1122 independently alongside it. #945 and nodes-cli are unchanged.
- Exact-head Check runs [47824166609](https://github.com/07egta/NODES/actions/runs/47824166609) and [47823808819](https://github.com/07egta/NODES/actions/runs/47823808819) both failed on Linux formatting; Windows was skipped. Applied all four exact rustfmt hunks from #1120's Linux job 146646050170 after matching their context against that head. The revised source must still pass formatting, compilation, strict Clippy and tests; no quality gate was weakened.
- A valid first modern request pins the wire era only, while each modern request must still supply its own metadata. Legacy cannot mix in modern requests after initialization. Malformed metadata does not select an era. Duplicate active IDs receive an uncorrelated error rather than a second reply to the same ID. All reader exits, including oversized or incomplete frames, request cooperative cancellation of active work. Completed edits cannot be undone by a late disconnect.
- Added subprocess cases for direct modern use with no successful discovery, unsupported-version data, structured/text parity, missing or malformed metadata, era separation, 2025-06-18 structured compatibility and EOF with an unterminated frame. Existing tests cover 2025-11-25, 2025-03-26, 2024-11-05, isolated project handles, size bounds and cancellation/commit races. The partial-frame test asserts empty stdout and the diagnostic on stderr.
- The current implementation is intentionally single-flight with a busy error; no hard OS deadline or memory sandbox, no cross-process persistent workspace, and no claim of full MCP conformance. In particular, modern workspace state is explicit through application-level handles; OpenCode pooling must remain off to avoid sharing a private workspace. The existing five-second budget is cooperative. Rust tools and OpenCode are not installed in the execution environment and a direct GitHub clone failed DNS. All new Rust tests and real client tests are unexecuted here.
- Official references rechecked: https://modelcontextprotocol.io/specification/2026-07-28/basic/index ; https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning ; https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/stdio ; https://modelcontextprotocol.io/specification/2026-07-28/basic/patterns/cancellation ; https://modelcontextprotocol.io/specification/2026-07-28/server/discover ; https://modelcontextprotocol.io/specification/2026-07-28/server/tools ; https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle ; https://opencode.ai/docs/mcp-servers .
- Manual client gate: build nodes-agent with the exact candidate SHA on Windows and Linux; use the installed OpenCode version and record it, run MCP local connection with pool disabled in auto, legacy and 2026-07-28 modes, list tools, call agent_status, validate structured data, exercise denied edits, cancellation, and exit. Record stdout/stderr, timings, exit status and source SHA; do not claim completion if any mode is untested. Configuration generation and GUI integration remain separate.

## Dec 7 follow-up: malformed notifications and request correlation

- Audited #1162 at e02d30184cf3ab5da3c5972cd2e74d738884cc54 against the official 2026-07-28 stdio, cancellation, versioning, tools and 2025-11-25 lifecycle/base specification. The previous Check run 47837650731 was queued when inspected; no pass is inferred. Main at the audit was db4e2d07ffa13e790e50d19e52a29ba082d2fdcd.
- Reject malformed cancellation notification parameters (missing/invalid requestId, non-string reason, non-object metadata), without emitting any notification response or changing active cancellation state. Do not allow malformed initialized metadata to advance a legacy session. Preserve ID correlation and reuse of a completed modern request ID. Legacy clients themselves must use unique IDs within their session; this server does not retain an unbounded history of legacy IDs.
- Added one deterministic notification-validation unit test and two actual-child-process regression tests (14 subprocess cases in total). These tests are authored, not executed. No GUI, configuration generator, individual graph operation, workflow, or dependency was changed.
- Official OpenCode documentation confirms auto, legacy, and 2026-07-28 local modes. For a model-free connection smoke check, in a disposable project with a hand-written test configuration (mcp.servers, local absolute nodes-agent path, --empty, pool=false), run opencode --version and opencode mcp list for each mode. Require the NODES test server to be reported connected; this alone does not prove tool execution or cancellation. Complete the real client tool-call, cancellation and shutdown gate separately on Linux and Windows, recording exact binary/source SHA, client version and evidence. Do not treat the subprocess fixture as OpenCode itself.
- Keep #1162 as the sole candidate; #809/#943/#1120/#1122 are overlapping, not additional merge prerequisites. Keep draft and #1031 open. No local cargo/rustfmt/OpenCode or direct GitHub clone DNS in this environment; exact updated SHA checks must be observed, not inferred.
