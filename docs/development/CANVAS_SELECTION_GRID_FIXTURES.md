# Canvas selection layout: operation fixture (2026-12-08)

Base main: `29305e2b9b9015ac1143966cab004438eed03623`.

## Scope

- The existing **整列ほか** menu gains **選択：格子状に配置**. This is an explicit layout operation, not the drag-time snap control. It rearranges only live selected cards using their visible sizes, in canvas world coordinates. The number of columns is ceil(sqrt(N)); each cell is at least the maximum selected card size plus one 24-unit grid interval, rounded up to a grid multiple. The anchor is the selected minimum X/Y rounded down and, if necessary, shifted as a whole to stay within the saved node-origin limit.
- Sort by Y, then X, then node ID; selection insertion order and graph storage order do not decide ties. Repeating the operation is idempotent for valid ordinary card sizes. Non-selected nodes, wires, parameters, IDs, group membership, notes, zoom and pan are not edited. This is not obstacle avoidance against unselected nodes.
- PR #891 already owns the improvements to alignment/distribution math and drag-time snap bounds; #1132 owns snap control changes; #1154 owns selected topology layout/guides. Do not duplicate or overwrite them. This PR adds ordinary-coordinate fixtures for the six existing alignment operations and both distribution axes, plus a distinct explicit grid command.
- Main has no position-lock state on Node, Group or GraphCanvas. Off disables evaluation and baked fixes the evaluated value, not the card's location. The fixtures preserve the off flag, fixed value payload and saved inputs, group membership, notes, and the full graph except selected positions. A fixed-value card may move without unfixing its value. Genuine position-lock exclusion is **unsupported/unverified**, not a passing test; adding a lock feature would require separately coordinated UI/model policy. Do not equate unselected nodes or value fixing with position locks.

## Exact expected coordinates

The initial selection is Add A=(12,24), Reroute B=(299,195), Add C=(657,482). Add cards are 218×126, Reroute is 34×26. A fourth unselected Add at (17,19) stays unchanged, as do both connections. C is disabled (off).

| Command | A | B | C |
|---|---|---|---|
| Left | (12,24) | (12,195) | (12,482) |
| Horizontal centre | (292,24) | (384,195) | (292,482) |
| Right | (657,24) | (841,195) | (657,482) |
| Top | (12,24) | (299,24) | (657,24) |
| Vertical centre | (12,217) | (299,267) | (657,217) |
| Bottom | (12,482) | (299,582) | (657,482) |
| Horizontal gap 196.5 | (12,24) | (426.5,195) | (657,482) |
| Vertical gap 153 | (12,24) | (299,303) | (657,482) |
| Grid | (0,24) | (264,24) | (0,192) |

All expected coordinates above are independent arithmetic oracles, not captured product output. Tests call the existing production layout APIs and the new command. Zoom factors 0.25/1/2, stable ties, negative anchor, stale selections, positive origin limit, grid idempotence, menu availability for live selections, fixed values, annotations and existing History undo/redo are covered. Test execution is required to establish actual results.

## Reproduction

```sh
cargo test --locked --bin NODES canvas::grid_layout::tests
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

Windows desktop manual acceptance (not performed in the connector environment):

1. Add two Add nodes and a Reroute; place apart, add an unrelated unselected node, connect wires, and disable one selected node. Select three cards by the normal multi-selection gesture.
2. Open **整列ほか**. Run each of the six alignment and two gap commands separately, undoing each edit before the next. Compare the actual visible edges/gaps, verify unselected cards and connections stay unchanged.
3. Choose **選択：格子状に配置**. Expect a two-column grid with at least 24 world units between cell bounds; invoke it again to check no drift. Confirm zoom/pan are unchanged; use existing Undo/Redo and compare both original and arranged positions.
4. Repeat at different canvas zooms and Windows display scaling, including with drag snap toggled off and on. This command must not depend on the drag snap setting. Try empty/one-node selections (disabled), and groups/notes (not relocated). A separate positional-lock feature is not present in this baseline.
5. Record the tested commit, Windows build and screenshots. Do not infer a native UI pass from headless coordinate fixtures alone.

No new dependencies, graph schema, evaluator, persistence, virtualization or Undo infrastructure changes.
