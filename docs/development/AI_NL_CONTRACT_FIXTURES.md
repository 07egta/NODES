# AI design-request contract fixtures (offline, draft)

Base source revision: `29305e2b9b9015ac1143966cab004438eed03623`.

## Scope and provenance

The fixtures pair Japanese design requirements with hand-authored structured responses.
They are synthetic mocks, not model transcripts, and contain no credentials, external
assets or third-party designs. The project license applies. Real model/provider,
version, sampling settings, raw response, latency and success rate are **unmeasured**.
`real_model: null` is deliberate, not zero failures or a model pass.

Current main provides Graph API v1 (`src/graph_api.rs`) and experimental
`PortProject` (`src/multi_port.rs`), but not the natural-language provider
integration from open PR #945. #1110 owns guarded graph editing, #1131 owns the
typed capability interface, #943/#1120/#1162 own MCP, and #1113 owns real OpenCode
E2E measurement. Their changed filenames were inspected where relevant; this
change does not alter their production code, harnesses, or shared workflows.
No dependency on an unmerged PR.

## Prompt/output contract for a future provider

Give the provider the live allowlisted `graph_api::catalog()` for the exact
source revision, not an invented list of Grasshopper component names.
Ask for a single JSON object with `api_version: 1` and `edits`.
Use registered snake_case kinds and stable input keys, not Japanese labels
or UI indices. Add aliases before references, use only one source per target
input, use numeric defaults/ranges and actual data types. Do not invent
nodes or insert scripts/file access. Return unsupported requirements explicitly
outside the executable request; never substitute a different shape silently.
Validate the complete candidate with the existing API and evaluator before
calling it successful. The mock fixture is a corpus, not a new LLM runtime,
prompt parser or approval policy.

v1 connect has an implicit primary output (PortId 0); sending a `from_port`
field is rejected. The separate named-port fixture exercises the existing
experimental PortProject API with a real X output (PortId 1), not a v1
extension or a production multi-output migration. Port IDs are scoped to
node kinds. No fallback from an unknown ID to primary output is allowed.

## Oracles

- Circular pattern: four explicit Cartesian points at cardinal directions;
  the initial Number node drives X on the seed Point. No duplicate 360-degree point.
  Editing the same upstream number to 15 must move all four points to radius 15.
- Grid: six explicit row-major points, 12 x 8 model-unit pitch, Number drives dx.
  Changing dx to 16 must preserve row count and Y spacing.
- Container: a single preview mesh; expected axial extent 80, then 120 after
  editing the upstream Number; a circular open rim with radial thickness 2;
  finite vertices, index bounds, two faces per undirected boundary edge.
  The nominal radius is the vase profile control, not its maximum radius;
  the documented native profile gives outer top radius 0.94 x 30 = 28.2.
  Counts derive from two (layers+1)-ring walls, two floor centers and the rim.
  This does not certify self-intersection freedom, exact B-rep, or printability.
- Named output: Point X=7 plus 5 yields 12. Primary Point -> numeric input,
  unknown output ID and unknown target input must fail without mutation.
- Invalid responses: unknown node/field, wrong key/type, dangling alias,
  duplicate target, cycle, fractional count, script and geometry-dependent
  invalid thickness. Parse/build/evaluation rejection stages are distinct.

## Reproduce and evidence

```sh
cargo test --locked --test ai_nl_contract_fixtures
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

The existing Check workflow includes the integration test through
`cargo test --all-targets --locked` on Linux and Windows. The develop branch
also triggers push CI on its exact head. Its run may be cancelled by the
normal PR Check concurrency group. The independent path-filtered AI NL contract
workflow checks out the exact PR head SHA, verifies it, and runs the focused
Rust test; normal PR Check still evaluates the synthetic merge candidate.
Do not conflate those results. The authoring
environment has no cargo/rustfmt and direct clone DNS failed. Tests are authored
but not locally executed; the PR records the observed CI run state.
Do not mark real model or Windows GUI success from mock or hosted CI.

Next integration: after #945/#1131 land, replay the same prompts using their
actual provider/capability boundary and record the returned raw requests and
model/version/conditions separately. Compare semantics (not exact edit
sequence), reject unsafe/invalid outputs, and use #1113 for actual OpenCode
evidence. A request that builds but produces an error, wrong shape or empty
result is not a success. Keep the PR draft until exact-source gates pass.
