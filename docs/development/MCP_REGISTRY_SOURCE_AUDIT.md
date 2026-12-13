# MCP registry source audit (2026-12-09)

**Audit only / Draft, do not merge automatically.** No production MCP tool, Graph API, capability catalog, dependency, or workflow is changed.

## Provenance and coordination

- Starting main: [ce63f51c848f4d91eea199396165a292f2e11f2d](https://github.com/07egta/NODES/commit/ce63f51c848f4d91eea199396165a292f2e11f2d). Recursive Git tree: 2,266 entries, not truncated. No `src/bin/nodes-agent.rs` or MCP module was present; root Cargo manifest and CLI source were inspected. The current `nodes-cli catalog` invokes the native Graph API, not MCP `tools/list`. Treat main's MCP runtime as **not available**, not a successful empty MCP response.
- Single comparison candidate: [#1162](https://github.com/07egta/NODES/pull/1162), exact head [c12b0870a0fc44aba4688480aaae732b97696008](https://github.com/07egta/NODES/blob/c12b0870a0fc44aba4688480aaae732b97696008/src/bin/nodes-agent.rs), file blob b8dba5f0d132b928e3bc366e12d52e1e3af4a742. It is a separate, unmerged Draft, not shipped functionality. Alternatives #809/#943/#1120/#1122 are not cumulative implementations.
- [#1437](https://github.com/07egta/NODES/pull/1437) owns independent runtime JSON Schema / missing, invalid, nested argument checks; [#1742](https://github.com/07egta/NODES/pull/1742) owns argument-validation implementation; #1456 owns formatting/envelope repairs; #1231 owns new typed port tools; #1131 and #1887 own capability catalog and GUI. No duplicate implementation or runtime matrix is added here.

## Reviewed source definition oracle

All rows describe the candidate only. R = project (string) and revision (nonnegative integer); N = R plus node (canonical decimal string). The offset (nonnegative integer) is optional. Edit request = R plus request (object with required api_version and edits). All top-level schemas disallow additional properties. Names and English descriptions are checked verbatim against independently recorded source expectations; the dispatch witness is a static check, not proof of execution.

| Name | Required / optional | Visibility | Reviewed implementation boundary |
|---|---|---|---|
| agent_catalog | none / offset | default | Paged native allowlist from graph_api::catalog, which filters permitted kinds |
| agent_status | none | default | Process-local workspace ID, revision, permissions, evaluation state; not persistent |
| agent_graph | R / offset | default | Paged native nodes, parameters, connections at the verified revision |
| agent_node | N | default | Read the native node, not arbitrary shape geometry |
| agent_evaluate | R | default | Evaluate revision and retain evaluation in memory; not saving or manufacturing certification |
| agent_errors | R / offset | default | Errors from retained evaluation; evaluate first |
| agent_geometry | N | default | Type/count/sample bounds for point, curve and mesh; unsupported bounds types counted, not exact geometry certification |
| agent_preview | Edit request | default | Apply/evaluate a cloned candidate; diff, aliases and diagnostics; no committed edit |
| agent_edit | Edit request | opt-in --allow-edit | Revision-bound atomic in-memory edit; not persistent CAD or file save |
| agent_export_3mf | N | opt-in --allow-export | Bounded hex-encoded 3MF bytes, explicit meshes from successful evaluation; does not write a file |

`readOnlyHint` is true except agent_edit; evaluate updates its internal retained evaluation, so read-only does not mean no internal cache change. The geometry/export tools have prerequisites not expressed by the top-level inputSchema; the caller must obtain the workspace/revision, evaluate and inspect errors. No arbitrary STEP/STL/file save/live GUI/CAD operation is implied by this list. The existing candidate's input schemas do not fully capture Rust integer range and float representations, node ID bounds, or catalog-dependent kind/alias restrictions (see #1437). Do not treat this source audit as full Schema conformance.

## Reproduction

Developer-only optional Node.js 18+ (no packages, no added product runtime). JavaScript is used only so the same pure source assertions can run on connector-returned text when Rust and direct repository cloning are unavailable. A compiled Rust integration test would require an integrated server and duplicate #1437's existing runtime test. No Rust or other production language boundary changes.

From a checkout containing both commits (Windows PowerShell or Linux):

```
node scripts/audit_mcp_registry_source.mjs c12b0870a0fc44aba4688480aaae732b97696008
node scripts/audit_mcp_registry_source.mjs ce63f51c848f4d91eea199396165a292f2e11f2d
```

The first should return 10 registered/dispatch names (8 default, 2 opt-in), 117 checks and eight rejected single-source mutations. The second exits nonzero because main lacks the source; this is an explicit unavailable state, not an implementation failure. The fixture uses `git show` on an exact SHA and does not switch branches or launch NODES. It is source-layout-specific: an intentional refactor or wording change requires re-review. Its witness checks cannot establish complete control flow, JSON Schema evaluation, absence of all side effects, or actual RPC execution. No regular expression is used as a general Rust parser.

## Recorded evidence

- Exact candidate source fetched by SHA through the GitHub connector. Pure audit and mutation functions actually executed against that full source: **117 static checks passed, 8/8 mutations rejected** (description, name, permission, dispatch name, required field, decoder, extra non-prefixed tool, missing exporter witness). This is not a Rust test run. The CLI wrapper was not executed against a local clone.
- Starting main [Check 48285624337](https://github.com/07egta/NODES/actions/runs/48285624337) pending at inspection.
- Candidate [Check 47938157015](https://github.com/07egta/NODES/actions/runs/47938157015) completed failure at Linux formatting; Windows skipped.
- Existing runtime fixture [Check 48014152206](https://github.com/07egta/NODES/actions/runs/48014152206) completed failure at Linux formatting; Windows skipped. This does not verify the runtime fixture itself.
- Local environment: no cargo/rustc; git ls-remote failed DNS resolution. No compiled MCP process, real OpenCode session, Windows test, or runtime schema/semantic pass claimed. Existing Check does not invoke the developer-only JS fixture; exact PR-head CI is recorded separately in PR body.

## Next acceptance gate

Integrate the single chosen MCP candidate under its owner's coordination. Re-audit the exact integrated source SHA, build the binary on Windows and Linux, run #1437 runtime matrix and existing protocol tests, verify actual advertised descriptions and positive/negative calls. Only then report MCP support in main. Keep #1031 open until runtime evidence passes. No merge requested.
