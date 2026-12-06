# AI graph planning / 自然言語設計

Base: `3fcf10c7d256823d7da57dfde5fd212e77a98422`.

Reuse `graph_api::catalog`, `parse_request`, `apply`, and `project_diff::compare`. Open #809 owns the read-only MCP stdio adapter; #819 owns baked/control diff improvements. No modifications to those modules, evaluator, registry, persistence or dependencies. The only shared edit will be the public module declaration in `src/lib.rs`.

AI output is an untrusted graph edit request, not executable code. The new module will provide a provider-neutral context, strict parsing, policy validation, suggestions, preview and explicit revision-bound commit. Existing native safe-API limitations remain. No live LLM service, network or file operation is enabled by default.

Local cargo/rustc absent; direct clone DNS failed. Tests must run on exact PR head before merging.
