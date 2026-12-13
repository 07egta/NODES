# AI evaluation diagnostic evidence (independent adapter)

Base main: `29305e2b9b9015ac1143966cab004438eed03623`. Draft only.

## Scope and interface

`cargo run --locked --bin nodes-ai-diagnose -- PROJECT.morph`

The standalone Rust binary is an opt-in read-only adapter for an external AI
host, using the existing restricted Graph API evaluator, diagnostic root/blocked
report and failure input inspection. No LLM calls, edits, saves, evaluator
isolation, geometry changes, dependency changes or changes to existing CLI/MCP
transports. The existing package artifact scripts do not yet ship this extra
binary explicitly. No integration with pending AI PRs is assumed.

- Node IDs are decimal strings. Root candidates are dependency inference, not
  proof of a unique cause; blocked nodes show existing upstream roots.
- Missing required inputs and observed type mismatches include the declared
  port, expected type, source node (when present), and observed path/item.
- Numerical observations reuse existing input checks; transformed, unavailable
  and limited previews are not evidence of valid inputs.
- Only the exact existing three-point curve degeneracy message for the
  matching node kinds is classified as reported degeneracy. Other operation
  failures retain the original bounded message without guessing the reason.
- The existing validator rejects structural errors before evaluation. For its
  exact cycle rejection, a read-only witness is recovered from the same v1
  bytes only if the original graph validator independently confirms the cycle.
  At most one cycle is shown, with 64 edges maximum; a truncated witness or
  unrelated validation error cannot authorize a targeted suggestion. The raw
  graph is never evaluated. Existing legacy input normalization is reused;
  if normalization or confirmation fails, no witness or IDs are fabricated.
- At most 32 root and 32 blocked entries are exposed; counts/truncation are
  explicit. A cancelled/incomplete evaluation never yields node proposals.
  Evaluation has a cooperative 30-second budget, not a hard wall-time limit.

## Evidence gate

Run `nodes-ai-diagnose PROJECT.morph --check-proposal 'JSON_OBJECT'` with
one object copied from the report's `proposals` list. A proposal is accepted
only when it exactly matches a generated inspection recommendation for the
new evaluation; arbitrary text, extra keys, invented ports, node IDs, facts
and edit operations are rejected. No proposal is executed, even when accepted.
The adapter does not prove model reasoning correctness, validate arbitrary
natural-language prose, or establish a live GUI session revision. This is not
an authorization mechanism for applying edits.

Exit 0 means a complete report (including reported node failures), and any
supplied proposal passed the evidence gate. Exit 1 means project rejection,
incomplete evaluation, rejected proposal, or output failure. Exit 2 means
invalid command usage. For a structurally rejected project the JSON may still
contain a cycle witness; exit 1 remains mandatory.

## Verification and coordination

`cargo test --locked --test ai_diagnostic_evidence` exercises real evaluator
fixtures, a raw invalid cycle, negative proposal controls, unaffected valid
graphs, transformed-input stale proposal rejection and file-byte preservation.
Existing Check workflow runs formatting, Clippy and all targets, including
this auto-discovered binary and test. The develop branch matches its push
trigger, but a PR run may cancel the push run in the shared concurrency group.
A separate AI diagnostic evidence workflow checks out the exact PR head SHA,
runs the fixture, and performs formatting and targeted Clippy checks.

Reviewed #945 (planning), #1126 (workflow/CLI), #1138 (read adapter),
#1110 (guarded graph API), #1210 (core cycle diagnostics): no shared file
modified. Integration with those features remains separate. No actual LLM
or Rhino/Windows desktop GUI test is claimed. Local Cargo and direct network
are unavailable in the authoring environment; compilation and CI results
must be checked at the exact commit SHA before any integration.
