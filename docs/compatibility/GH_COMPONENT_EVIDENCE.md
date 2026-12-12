# Grasshopper component evidence / 互換性検証基盤

## Scope and current status — 2026-12-07

Reviewed main: `f19b5ba7308be052fc06a8657c065667c6e0b027`. Related #405 and #372, not closed. #405 concerns remaining Curve/Surface nodes, including fillet/tangent/frame/torsion/side and surface frames/transpose. Checked actual changed files of #948 (registry audit), #865 (Data Tree properties/performance), #944 (practical design workflows), #886 (curve/surface implementation). Existing `tests/grasshopper_coverage.rs` checks registry and historical catalog invariants; it does not execute Grasshopper reference comparisons.

This PR only adds component fixtures, an independent integration test, and reports. No production sources, node registry, Data Tree implementation, GH parser, Cargo dependencies or workflow files are changed. No unmerged PR dependencies.

**Initial inventory: 34 cases — 24 public-spec-derived, 4 NODES-only contracts, 6 pending, 0 real Grasshopper captures.** See [initial inventory](GH_COMPONENT_EVIDENCE_INITIAL.json). This is a plan/count of fixtures, NOT a result of executing NODES. Rust compiler and Rhino/GH were unavailable in the authoring environment; existing Check is the first compilation/execution. No claim of passing cases or measured compatibility percentage is made.

## Run

From repository root (Linux / PowerShell):

```sh
cargo test --locked --test gh_component_evidence -- --nocapture
```

The existing Linux/Windows `cargo test --all-targets --locked` automatically runs these tests. The runner writes `target/gh-component-evidence.json` with each graph, evidence class, expected and actual values, per-output comparison results, and category totals. GitHub Actions also receives a category table through `GITHUB_STEP_SUMMARY`, without modifying shared CI configuration. The full JSON is local to each runner; it is not automatically uploaded as an artifact. Use `NODES_GH_COMPAT_REPORT` to choose another destination and `NODES_GH_COMPAT_SOURCE_SHA` to set a source revision (otherwise Actions supplies GITHUB_SHA; outside CI record git HEAD and dirty state separately). Do not treat a caller-provided SHA as proof of a clean build.

Malformed fixtures, runner errors (including upstream failure or missing output), NODES-policy mismatches and actual GH-reference mismatches fail the test. Public-spec mismatches are reported without blocking unrelated PRs by default, since these are exploratory expectations. Set `NODES_GH_COMPAT_STRICT=1` to gate on them too. A GH case can be pending without failing. CI success is therefore not a whole-suite compatibility claim. The comparator has its own regression tests for order, types, paths, empty branches, error vs successful output, and N/A rates; a report regression verifies that specification and NODES policy matches never increment reference results.

## Fixture contract

File: `tests/fixtures/gh_component_evidence/cases.json`, schema version 1.

- Unique `id`, `family` (GH1 or GH2), GH category and component name. Separate `evidence` classes: `public_spec` (URL and derivation/limits), `nodes_policy` (not GH evidence), `grasshopper_run` (actual archived capture), `pending` (reason only; no fabricated graph or output).
- `graph.target` gives the serialized NODES node ID and explicit numeric controls. `graph.inputs` connects one explicit source per port. Sources may be baked typed values, including numbers, XYZ points, polylines and triangle meshes, or actual source nodes. Paths are ordered nonempty arrays of unsigned indices. Empty tree and empty branch are distinct. The target is always evaluated, never baked.
- `outputs` is the ordered list of GH output names with explicit NODES stable port mappings. Legacy primary is 0; Dispatch A/B are 1/2. This checks the contents of mapped ports individually in declared output order, not discovery of the GH runtime port order. `exact_tree` compares paths, branch/item counts, and typed values in order; `ordered_items` compares values/order only and deliberately makes no tree-layout claim. `error` requires an evaluated target error, not an upstream failure or empty result. `unobserved` marks a missing adapter or intentionally excluded output with a reason and no port.
- Numeric checks use finite values, exact comparison when both tolerances are 0, or |actual−expected| ≤ abs_tol + rel_tol × |expected| with explicit tolerances. XYZ points compare components. Unsupported output types are explicitly reported, not coerced into a number or counted as a match. Current observation adapters do not support GH-native Boolean/Integer distinctions, Null, text, plane, transform, curves/surfaces, complete mesh outputs, runtime warning severity, UI behavior, or GH document/file execution. Numeric flags and point-encoded vectors are not proof of type parity. Extend observers separately before using those features as actual-run evidence.

### Adding a real reference capture

Do not upgrade a spec-derived case simply because it matched NODES. Run the exact component on the intended Grasshopper family/build and archive the data under `tests/fixtures/gh_component_evidence/captures/`. Create a separate case with evidence kind `grasshopper_run`, exact `build`, component GUID and repository-relative `capture` JSON path. The capture must include:

- `schema_version: 1`, `family`, `build`, `component_guid`, `case_id`
- `captured_utc`, `capture_method` (reproduction instructions), `settings` (document units/tolerances, lacing, input data access, defaults/modifiers and culture), `gh_inputs` (original typed inputs), `input_mapping` (explicit mapping to NODES graph)
- `nodes_graph` (same normalized graph object as fixture), `observed_outputs` (same ordered output descriptors as the fixture, using measured GH values/paths, not NODES output)

The runner validates capture identity, provenance fields, GUID format, exact graph and output equality, repository-relative file and all declared ports. Actual-run cases reject values-only and unobserved outputs. Preserve original .gh/.ghx/capture evidence where available and review the mapping, build, raw results and settings; the runner cannot independently authenticate that a manually authored JSON was produced by GH. Runtime warnings or different typed outputs need an extended schema before they are claimed as equivalent. One matching capture establishes only that case and its scope, not the entire component or version family.

## Category reporting and denominator

The historical `docs/compatibility/gh_catalog.json` is a curated inventory: GH1 101 candidates and GH2 35 curated candidates at this base, not a current full inventory, and not an oracle. Keep the GH1 and GH2 denominators separate. Fixture components outside this curated catalog are still reported but do not inflate its denominator.

Per family/category:
- Catalog candidate count, candidates without any comparable public-spec or real-run case, and candidates with any matching actual GH case (not fully verified components).
- Public-spec matches / comparable public-spec cases and actual GH matches / comparable actual GH cases, each with explicit denominators. A zero denominator produces JSON null / N/A. Different exact GH builds are reported separately and not pooled into a rate. NODES-only, pending and runner errors have separate counts.
- Case counts are not component counts; partial outputs, unknown paths and unmatched reference cases are visible in the detailed JSON. No global GH compatibility percentage is published.

## First evidence backlog

Capture exact GH1 and GH2 versions separately on a licensed installation. Prioritize #405 curve fillet, tangent/frame, torsion, curve side, surface frames/transpose, invalid radius/domain and periodic boundaries. Also capture division-by-zero severity and outputs, null/empty/Unicode Panel behavior, Display, multi-output geometries, and Data Tree paths with mixed depths. Add actual typed observers before scoring unsupported outputs. After Check completes, review the real report, address fixture defects without altering production implementations in this PR, and record the exact tested SHA.
