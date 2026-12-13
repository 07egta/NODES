# Stream routing compatibility audit

Status: active
Base main SHA: `29305e2b9b9015ac1143966cab004438eed03623`
Branch: `audit/stream-routing-20261208`

## Scope

Audit the existing GH-style data-routing nodes only:

- `SetWeave`: port order (`pattern`, `a`, `b`), cyclic pattern selection, unequal stream lengths, exhausted and explicitly empty streams, invalid/empty patterns, and missing required wires.
- `StreamFilter`: gate index selection of the complete A/B data tree, exact preservation of paths and empty branches, selected-input absence, and invalid gate values.
- `StreamGate`: equality of gate and per-instance output index, complete-tree pass-through, inactive empty output, empty branches, and missing data.

The contribution will add public-spec-derived fixtures and tests in an existing test target. It will not claim that a Rhino/Grasshopper runtime oracle was executed.

## Initial findings

- `SetWeave` is a two-stream list adapter. Its current port order is Pattern, A, B; the adapter repeats the pattern and skips a depleted stream when the pattern next selects it. It rejects an empty pattern and selectors other than 0 or 1.
- `StreamFilter` selects one complete tree using gate 0 or 1. Existing PR #562 owns the separate behavior for an unconnected, unselected arm. This contribution will not duplicate or change that work; missing selected inputs remain an error.
- `StreamGate` is represented by a single-output NODES adapter with Gate, Data and Output-index inputs. Matching indices pass the complete tree; nonmatching indices return an empty tree. The GH1 component's dynamically added output ports are not being implemented here.
- GH1 Weave and Stream Filter can add more stream inputs through their input managers. The current NODES nodes expose two streams; dynamic-port expansion is outside this node-local audit. GH2 Weave has a separate stop-rule input and is not used as a GH1 oracle.

## References

- GH1 Weave interface: https://grasshopperdocs.com/components/grasshoppersets/weave.html
- GH1 Stream Filter interface: https://grasshopperdocs.com/components/grasshoppersets/streamFilter.html
- GH1 component behavior overview: https://www.applicraft.com/ghcp_sets/
- Unequal-stream Weave behavior (community explanation): https://discourse.mcneel.com/t/stream-filter-is-not-working/215897
- GH2 Weave specification (kept separate): https://www.rhino3d.com/docs/grasshopper2/specs/000000001d5c45f3aeef96c2e52c4526.html

## Exclusions

No changes to shared Data Tree matching, dynamic or multi-output infrastructure, Cluster, conditional/loop evaluation, renderer, PBR, persistence schema, or unrelated Set nodes. No changes to PR #562 or other open PRs.

## Planned validation

- Add an independent JSON fixture under `tests/fixtures/`.
- Exercise it through the existing adapter and graph evaluator APIs from `tests/node_access_contracts.rs`.
- Check formatting, Clippy with warnings denied, all-target tests, and the PR's exact-SHA GitHub Actions Check workflow.
- Record the tested commit SHA and distinguish CI results from any local test run.
