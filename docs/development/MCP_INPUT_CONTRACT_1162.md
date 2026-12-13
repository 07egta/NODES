# MCP input contract audit — #1162

Status: **source-reviewed; binary fixtures not executed**. Refs #1031 and #1162,
not a closure. This is a test-only stacked follow-up, not another MCP server.

## Pinned implementation and coordination

- Audited parent: `c12b0870a0fc44aba4688480aaae732b97696008`
  ([#1162](https://github.com/07egta/NODES/pull/1162)).
- Audit anchors: [agent argument structs and dispatch](https://github.com/07egta/NODES/blob/c12b0870a0fc44aba4688480aaae732b97696008/src/bin/nodes-agent.rs#L102-L148),
  [edit schema](https://github.com/07egta/NODES/blob/c12b0870a0fc44aba4688480aaae732b97696008/src/bin/nodes-agent.rs#L539-L598),
  [tool registry](https://github.com/07egta/NODES/blob/c12b0870a0fc44aba4688480aaae732b97696008/src/bin/nodes-agent.rs#L723-L814),
  [call dispatch](https://github.com/07egta/NODES/blob/c12b0870a0fc44aba4688480aaae732b97696008/src/bin/nodes-agent.rs#L969-L1047),
  [native graph edit grammar](https://github.com/07egta/NODES/blob/c12b0870a0fc44aba4688480aaae732b97696008/src/graph_api.rs).
- #809/#943/#1120/#1122 are alternate candidates, not additive dependencies.
  #1231 extends the same parent with multi-output/port tools and its own script
  `scripts/test_agent_port_schema.py`; that work is deliberately excluded.
  The parent protocol test file and source are untouched.
- Only a new development script and this document; no transport, permission,
  registry, individual tool, graph API, dependencies or workflow changes.

## Official contract

References (version pinned to the actual agent, not an unversioned latest URL):

- [MCP 2026-07-28 tools](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)
- [MCP 2025-11-25 tools](https://modelcontextprotocol.io/specification/2025-11-25/server/tools)
- [JSON Schema 2020-12 core, object applicators](https://json-schema.org/draft/2020-12/json-schema-core#section-10.3.2)
- [JSON Schema 2020-12 validation](https://json-schema.org/draft/2020-12/json-schema-validation)

The server lists available tools, each with a valid object input schema;
without a dialect declaration the default is Draft 2020-12. Modern list
results have a complete-result envelope. Legacy results do not use that
envelope. The fixture uses valid modern request metadata including clientInfo,
and an explicit legacy initialization. Listing all tools in one page does not
require issuing a next cursor. Repeated lists should be deterministic.

`required` constrains field presence, `properties` constrains the provided
values, and `additionalProperties: false` rejects undeclared properties.
A discriminated `oneOf` with distinct `const` operation tags is a legitimate
closed set; literal `enum` is not required. An arbitrary string schema does not
advertise a finite enumeration of node kinds. Tool execution validation
failures should provide actionable feedback with `isError: true`; malformed
RPC calls (non-object arguments, missing/unknown tool name) are protocol errors.
Do not infer that all schema-valid inputs must succeed: workspace identity,
revision, topology, capabilities and geometry are stateful domain constraints.

## Expected registry at the parent SHA

All ten schemas use an object root and forbid unknown argument keys. Default
registry has eight tools; the two opt-in tools are listed separately.

| Tool | Required fields | Optional fields |
| --- | --- | --- |
| agent_catalog | none | offset |
| agent_status | none | none |
| agent_graph | project, revision | offset |
| agent_node | project, revision, node | none |
| agent_evaluate | project, revision | none |
| agent_errors | project, revision | offset |
| agent_geometry | project, revision, node | none |
| agent_preview | project, revision, request | none |
| agent_edit (opt-in) | project, revision, request | none |
| agent_export_3mf (opt-in) | project, revision, node | none |

The edit grammar requires API version 1 and 1–128 edits. Operations are
add, connect, set, disconnect, reset, move and remove. Every variant has its
own required fields and disallows extra fields. Position is exactly two
numbers. The runtime graph API uses the same seven serde tags; nested structs
also deny unknown fields.

## Differences — source-derived, pending actual subprocess confirmation

| Case | Published inputSchema | Predicted runtime | Classification |
| --- | --- | --- | --- |
| Omitted optional offset | valid | default 0 | match |
| Missing required field / null / incorrect type | invalid | serde error, tool isError | match |
| Unknown argument or unknown nested edit field | invalid | deny_unknown_fields, tool isError | match |
| Unknown op or API version 2 | invalid | rejected | match |
| 0.0 offset / 1.0 revision | valid integer under 2020-12 | integer deserializer rejects floating representation | structural mismatch |
| api_version 1.0 | valid const 1 | u32 deserializer rejects floating representation | structural mismatch |
| offset 18446744073709551616 | valid nonnegative integer | usize overflow | structural mismatch |
| revision 18446744073709551616 | valid nonnegative integer | u64 overflow | structural mismatch |
| node "18446744073709551616" | valid 20-digit pattern | native ID parse overflow | structural mismatch |
| kind "not_a_node_kind" | valid string | unknown NodeKind / not permitted | domain not advertised |
| add alias "bad alias" | valid length | native alias alphabet check rejects | domain not advertised |
| Valid but stale revision / unknown workspace | valid schema | explicit domain error | legitimate contextual rejection |
| Unknown tool name | not a listed tool | RPC -32602 | matches error convention |
| Non-object arguments | violates MCP call envelope | RPC -32602 | matches error convention |
| Extra RPC params key outside arguments | outside inputSchema scope | currently accepted | extension behavior, not an argument leak |

No production changes are proposed here. Implementation owner can either
publish bounds matching representable ranges or adjust decoding to accept
mathematically integral JSON numbers. For node IDs, a length-only regex is
not equivalent to the decimal u64 domain. Consider a stricter numeric-string
constraint and document catalog-dependent kinds/alias rules. Do not remove
runtime rejection to make schemas appear aligned.

The runtime model may impose additional limits (canvas bounds, parameter
ranges, alias uniqueness, permission-dependent node kinds, evaluation or
export requirements). These are not exhaustively checked here. Error envelope
classification is tested independently from message wording. The audit does
not certify MCP transport, cancellation, permissions, output schemas, or all
legacy revisions. #1231's new port tools need separate evidence.

## Reproduction (Windows and Linux)

No MCP client or SDK, no network at fixture runtime, no persistent project.
Python's independent validator is a development dependency only; it is
already the approach used in #1231, but this script has no dependency on that
branch. Install into a disposable development venv if necessary:

    python -m pip install jsonschema
    cargo build --locked --bin nodes-agent

Windows PowerShell:

    python scripts/test_agent_input_contract.py target/debug/nodes-agent.exe

Linux:

    python3 scripts/test_agent_input_contract.py target/debug/nodes-agent

Append `--strict` to also fail on the documented structural mismatches.
Default mode verifies the pinned contract, including known discrepancies
and explicit error feedback; an unexpected change fails, so update the
fixture and report when the implementation owner fixes a known discrepancy.
Domain gaps are logged separately from structural gaps. JSON output includes
version, case, category and actual error text; the final line counts checked
calls. A valid in-memory graph is built and evaluated before negative
tests, so failures are not confused with missing state. The final status
must retain the committed revision, node count and evaluation state.

The fixture uses separate subprocesses per wire version and tool-list
configuration, matching JSON-RPC IDs, one in-flight request, a bounded
response wait, and kill/reap on failure. It checks the ten advertised
schemas against an independent registry/operation oracle and validates
arguments with Draft202012Validator. Every required field is removed
individually; wrong types, nulls, extra keys, unsupported tags, nested
required fields, invalid list cursors and positive operations are covered.
No real MCP client is needed.

## Verification at submission

- Parent exact-head [Check 47938157015](https://github.com/07egta/NODES/actions/runs/47938157015):
  completed failure. [Linux job 147044238886](https://github.com/07egta/NODES/actions/runs/47938157015/job/147044238886)
  failed `cargo fmt --all -- --check` at `src/bin/nodes-agent.rs:1382`;
  check, Clippy, all-target tests and Windows skipped. Parent engine
  performance run 47938156867 skipped.
- Local standalone JSON Schema oracle sanity checks passed for seven scalar
  and object examples: integer-valued float, overflow integer, bool, const
  float/bool, overflow decimal string and forbidden extra key.
- Local Rust/Cargo/rustfmt unavailable and direct GitHub clone DNS failed.
  The actual binary/script run, Python script syntax check, new exact-head
  CI completion and Windows execution have not been verified at authoring.
- The existing Check workflow does not invoke the new Python script.
  Do not treat a green Check alone as proof of this independent contract.
  No shared workflow was edited; run the explicit command above in each
  environment after a verified build. Record exact HEAD/merge SHA, binary
  provenance, command, dependency version and output.

Keep draft and #1031 open. Do not merge this stacked test PR independently into
main or alter another contributor's branch.
