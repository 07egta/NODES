# Variable-output port audit — main negative control (#1403)

Pinned source: `54b8034b38e25038460ccc14e0ae30952ddf6565` (main at inspection).
Scope: independent tests and acceptance data only; no edits to the product, workflow, fixed port contracts, schema, evaluator, or other PRs. The new fixture is an abstract acceptance description, **not** a runnable NODES document or a captured Grasshopper oracle.

## Source audit

| Boundary | Evidence at pinned main | Finding |
|---|---|---|
| Ordinary model | [model.rs L83-L100](https://github.com/07egta/NODES/blob/54b8034b38e25038460ccc14e0ae30952ddf6565/src/model.rs#L83-L100), [L2665-L2710](https://github.com/07egta/NODES/blob/54b8034b38e25038460ccc14e0ae30952ddf6565/src/model.rs#L2665-L2710) | NodeSpec has a single output type; Node.inputs holds input-key → source NodeId; no instance-owned output schema or retirement ledger. |
| Experimental tagged graph | [multi_port.rs L17-L82](https://github.com/07egta/NODES/blob/54b8034b38e25038460ccc14e0ae30952ddf6565/src/multi_port.rs#L17-L82), [L90-L110](https://github.com/07egta/NODES/blob/54b8034b38e25038460ccc14e0ae30952ddf6565/src/multi_port.rs#L90-L110), [L330-L430](https://github.com/07egta/NODES/blob/54b8034b38e25038460ccc14e0ae30952ddf6565/src/multi_port.rs#L330-L430) | Fixed PortRef(node, port); Result, XYZ and Dispatch A/B declared from NodeKind only. Unknown output IDs fail validation. A target input accepts one wire. There is no add/remove/reorder-output API. |
| Tagged editor session | [session.rs L148-L214](https://github.com/07egta/NODES/blob/54b8034b38e25038460ccc14e0ae30952ddf6565/src/multi_port/session.rs#L148-L214), [typed_port_editor.rs L680-L745](https://github.com/07egta/NODES/blob/54b8034b38e25038460ccc14e0ae30952ddf6565/src/typed_port_editor.rs#L680-L745) | Wire gesture checks fixed declared IDs and an edit lease; typed editor shows fixed XYZ. Wire edit history is not dynamic output history. |
| Stream Gate | [gh_sets.rs L188-L198](https://github.com/07egta/NODES/blob/54b8034b38e25038460ccc14e0ae30952ddf6565/src/gh_sets.rs#L188-L198), [L704-L728](https://github.com/07egta/NODES/blob/54b8034b38e25038460ccc14e0ae30952ddf6565/src/gh_sets.rs#L704-L728) | The output selector is a setting, not an instance-owned port list; one returned Tree. |
| Persistence | [multi_port.rs L206-L241](https://github.com/07egta/NODES/blob/54b8034b38e25038460ccc14e0ae30952ddf6565/src/multi_port.rs#L206-L241) | Tagged reader validates strict envelope and rejects unrecognized fields; no durable dynamic lifecycle in this envelope. Normal desktop save is separate. |
| GHX inspection | [ghx.rs L440-L470](https://github.com/07egta/NODES/blob/54b8034b38e25038460ccc14e0ae30952ddf6565/src/ghx.rs#L440-L470) | Imported output records and explicit zero counts are evidence of parsing, not native editable dynamic endpoints. |

Conclusion: no native editable variable-output lifecycle found on the inspected main paths. Do not infer whole-repository absence solely from code search (the connector returned no matches even for known identifiers); inspected complete relevant source files, tree and excerpts. No claim of GH1/GH2 parity or Windows GUI verification.

## Coordination: do not duplicate the existing native implementation

- [#1403](https://github.com/07egta/NODES/issues/1403) is the lifecycle tracking issue.
- [#1117](https://github.com/07egta/NODES/pull/1117), inspected head `57b24ccf67e6e2ac33670b394492ec72da71a385`, is an open draft for the native model (not in main). Its changed files include src/multi_port/graph.rs and tests/native_port_graph.rs.
- [#1447](https://github.com/07egta/NODES/pull/1447), inspected head `3e0f2a34dcb2ea6a7554d48e1f85fd63e9dce082`, is an open stacked draft implementing dynamic edit/retire, explicit wire confirmation, stable IDs, lifetime bound and six model-level test functions. Inspected its dynamic.rs and tests/dynamic_output_retirement_1403.rs. Model-only, not a current ordinary editor or persisted feature. Exact-head PR Check 48038175530 was queued at inspection; parent Check 48037698258 was in progress. Neither is a verified pass.
- [#1237](https://github.com/07egta/NODES/pull/1237), head `9c04e37f580fe40dd7976a5ed198caee87af6a6f`, [#1235](https://github.com/07egta/NODES/pull/1235), head `2f19517f9fc09b92beb7b701095a6c4f2c6b72f9`, and [#1119](https://github.com/07egta/NODES/pull/1119), head `c85cf7bafb20256b160f033b166224b285407097` are open drafts for List Item, Sift and grouped outputs. This audit depends on none of them and changes none of their paths.

## Executable main negative controls

`tests/variable_output_main_guard.rs` uses actual existing PortProject/PortSession/PortEvaluator APIs, not a mock of dynamic editing. Three tests:
1. Unknown output IDs (including u32::MAX) cannot replace an existing Y wire or be requested; preserve serialized bytes and independent downstream scalar values 11, 29, 73.
2. Forged tagged wire endpoints and an explicitly unsupported declaration field are rejected at decode/open; the original document still reopens with correct wires and values.
3. An unknown output gesture or replacement cannot consume an existing redo, advance the lease, add history, or change any wire or value.

The fixed-point case intentionally stays fixed even after dynamic nodes exist. The hypothetical field is an unknown-field negative control, not a request to extend the tagged schema.

## Future lifecycle acceptance (not executed)

See `tests/fixtures/variable-output-lifecycle-audit.json` (14 scenarios; independent IDs, affected targets and numeric oracles). This data is deliberately not a second implementation of PortGraph. Once #1117/#1447 and the actual consumer owners integrate, translate scenarios into their real edit APIs; the declared future-only test data does not produce a passing lifecycle check today.

Minimum requirements:
- Stable node-local identity independent of label, display position and same-named re-add. Fixed IDs must not be editable. Avoid allocating by ID magnitude; bound active + retired identities.
- Atomic add/reorder/rename preserve every existing endpoint and the authored fan-in order. Explicit removal of a wired endpoint must display exact affected connections, support cancellation, and commit only after current confirmation. If the final API chooses a stricter reject-until-unwired policy, adapt that scenario without allowing silent rewiring.
- Remove only affected wires, keep surviving wire order and unrelated values, and reject stale gestures/confirmation. A removed identity must not bind to a fresh slot, including after save/reopen.
- An edit is one Undo/Redo transaction, or no edit on rejection/cancel. Undo restores the exact prior port/wire state and Redo the exact post-state; gesture epochs must not become valid accidentally. Treat the persistence/undo identity ledger as a native consumer contract, not an implemented feature on main.
- Reject unsupported legacy/GHX export without loss; no automatic mapping by ordinal or label. Actual GH behavior, desktop interactions and persistence remain unverified.

## Verification

Local checkout DNS failed; cargo, rustc, rustfmt unavailable. Authored tests are not run locally. Use existing Check workflow on this PR and exact push SHA (Linux fmt/check/strict Clippy/test; Windows hosted test/build after Linux). A PR merge checkout is not the exact head; confirm associated head and actual checkout SHA. No quality gate or GUI pass claimed. Keep draft, no auto-merge and no issue closure.

Commands: `cargo fmt --all -- --check`, `cargo check --all-targets --locked`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --locked --test variable_output_main_guard`, `cargo test --all-targets --locked`.

AI-generated using ChatGPT; human review not recorded.
