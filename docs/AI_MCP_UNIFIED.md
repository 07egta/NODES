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
