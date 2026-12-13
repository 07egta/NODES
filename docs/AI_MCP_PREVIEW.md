# NODES AI-native CAD: local MCP preview (experimental)

This first Rust-only slice reuses the native Graph API, evaluator, diagnostics and project diff. No new dependencies. It does not send project data to any model or network endpoint itself. A connected AI client may send tool results to its model provider.

Build from this branch: `cargo build --locked --bin nodes-mcp`. In OpenCode's configuration, add:

```json
{
  "mcp": {
    "nodes": {
      "type": "local",
      "command": ["C:/path/to/nodes-mcp.exe", "C:/path/to/design.morph"],
      "enabled": true
    }
  }
}
```

Use `--empty` instead of a project path for new designs. Restart the server to load a new snapshot. Only expose projects you authorize the client to read.

Tools: nodes_catalog (paged native node schemas), nodes_inspect (paged native IDs, wires and parameters), nodes_preview (Graph API v1 edits). A preview starts from the same immutable snapshot each time. It reports the diff, aliases, output item counts and native diagnostics; never writes a project. There is no file path, shell, script, commit or arbitrary command tool. Native graph evaluation is necessary but not sufficient to certify geometry or manufacturing. The cooperative five-second limit is not a hard process deadline. The client should impose its own resource and process limits.

For an accepted edit, explicitly review the original request and use the existing nodes-cli build/apply workflow with a new output filename, keeping the original as an undo point. This is manual, not a transactional GUI commit; the CLI re-evaluates the graph. See [CLI.md](CLI.md).

## Follow-up requirements (not implemented here)

- Typed operation planning from natural language, structured design intent and history, repair suggestions, conservative graph optimization, constrained parameter search and variant generation.
- Kernel-specific topology and tolerance validation for every produced geometry; manufacturing diagnostics must distinguish unknown from pass.
- Native GUI before/after shape preview, revision-bound approval and commit with undo/redo; permissions independent of model output.
- Dedicated local model adapter and external model compatibility; verify MCP lifecycle with actual OpenCode and local clients.
- Scoped test execution via approved test identifiers (no arbitrary shell).
- Compare against Rhino using repeatable task completion, error rates, latency and geometry accuracy; no superiority claim without measurements.

Validation: source added through GitHub, not compiled in the authoring environment. Run `cargo fmt --all -- --check`, `cargo test --locked --bin nodes-mcp`, strict Clippy and required Linux/Windows CI. Packaging and actual OpenCode interoperability are unverified.
