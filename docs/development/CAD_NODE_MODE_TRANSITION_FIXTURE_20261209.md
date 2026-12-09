# CAD / node workspace mode transition fixture (stacked Draft)

## Baseline and ownership
- Start-of-task `main`: `7d44a8f736e82c39f534561ed6067e5a94395474`.
- Parent Draft PR [#1128](https://github.com/07egta/NODES/pull/1128), pinned head `50d699bd93458db5ba3a139f1dc3dcf7feff859d`. Main does **not** yet contain the ordinary CAD workspace shell; this fixture is stacked on its isolated branch.
- #1128 owns mode selectors, panel layouts, hidden-CAD shortcuts and session layout/redo tests. [#1834](https://github.com/07egta/NODES/pull/1834) owns the **new-project** mode chooser, not switching the currently opened document. Neither PR is edited here.
- No changes to CAD objects, layers, references, Bake, data/evaluator/persistence schema, geometry, camera math, or viewport renderer.

## New focused regression tests
`src/app/mode_transition_tests.rs` is a sibling test module registered in `src/app.rs`.
1. CAD → Nodes → Mixed → CAD → Nodes: identical document contents, multi-selection, canvas pan/zoom, projection/display flags, dirty state, revision, pending computation, and history availability.
2. Nodes → CAD → Nodes while an uncommitted connection, wire palette and search are open: pending connection and transient popups are dismissed without mutating document, selection or canvas transform.
3. Re-select Nodes while still in Nodes: no effect on the active provisional connection or temporary focus state.
4. Repeated CAD/Nodes switches with a named, dirty document: retains file identity, model, selected IDs and dirty flag.

The tests use a screenshot-mode `NodesApp` fixture to avoid writing user preferences; this is **headless**, not a physical Windows GUI or independent CAD-object test.

## Expected checks
```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --bin NODES mode_transition_tests -- --nocapture
cargo test --all-targets --locked
```
On Windows manually repeat switching during a node text/IME edit and active pointer drag. Verify no lost committed edits, valid focus, restored canvas pan, primary and auxiliary camera orientation, selected native CAD objects after the independent-scene integration, and unchanged unsaved project. Save/reopen should be tested separately; switching alone does not serialize the workspace.

## Limitations / integration
- Parent #1128 is not merged, and its head is behind current main. This PR must remain Draft, **must not be merged into main**, and its 4 fixture tests are not claims of successful builds until exact-head Actions complete.
- Text/IME composition and native independent CAD object selection are manual/dependency follow-up cases; tests do not claim those are exercised.
- Reconcile #1128 with main before promoting this stacked fixture. Preserve the producer's existing tests. Do not count parent changed files as the fixture's own.
