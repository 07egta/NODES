# NODES local agent transaction server

Scope: a new standalone Rust executable `nodes-agent` for explicit, revision-checked editing of an operator-selected in-memory CAD graph. Existing read-only preview PR #809 owns `nodes-mcp.rs`; this change does not modify or depend on that draft. It does not alter GUI, evaluator, graph_api, file codecs, inference, or project persistence.

Protocol target: MCP 2026-07-28, JSON-RPC over local newline-delimited stdio. See https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning and https://modelcontextprotocol.io/specification/2026-07-28/server/discover. The modern protocol has per-request metadata and explicit application-level workspace handles. Legacy 2025-11-25 is not negotiated by this executable; #809 is the separate legacy preview proposal.

Security boundary: startup chooses the input project (or empty graph), permissions, and optional in-memory export. No tool accepts a path, URL, shell command, script, or plugin. Source project is never overwritten; graph edits exist only in this process. No HTTP listener. The launcher must be trusted; this is not an OS sandbox or multi-tenant authentication system.

Implementation and verification status are tracked in the draft PR.
