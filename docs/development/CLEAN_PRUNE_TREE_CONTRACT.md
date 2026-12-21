# Clean Tree / Prune Tree contract audit

Baseline: `29305e2b9b9015ac1143966cab004438eed03623`.

This change clarifies and tests the existing node-local behavior. The fixture is
derived from public GH1 references; it is **not** a captured Rhino/Grasshopper
runtime comparison. Do not report live GH parity from this evidence alone.

## State distinctions

| State | Native representation | Clean Tree | Prune Tree |
|---|---|---|---|
| Missing branch path | No key in `Tree.branches` | Does not create it | Does not create it |
| Empty tree | No branch keys | Remains empty | Remains empty |
| Empty list / explicit empty branch | Present path mapped to an empty item vector; there is no standalone `Value::List([])` variant | Removed only when the empty-branch switch is on | Kept when minimum count is 0; excluded when minimum is at least 1 |
| Valid zero item | Present `Value::Number(0)` slot | Preserved | Counts as one item |
| Null item | A present GH item slot, not an empty branch | Not representable by the current `Value` model | Not representable by the current `Value` model |
| Missing required wire | No connected input | Evaluation error, not an empty tree | Evaluation error, not an empty tree |
| Invalid payload | Rejected by the graph's checked-value boundary (for example, non-finite numeric payloads) | Not an item-level cleanup option | Not an item-level cleanup option |

The current `Value` enum has no list-valued item: a list is represented by a
branch's `Vec<Value>`. Therefore an empty list at a present path is exactly an
explicit empty branch; it is not a separate item-level value. A branchless
`Tree::default()` is distinct from either. The generic `data_tree::Slot<T>` type
distinguishes `Missing`, `Null`, and `Item(T)`, but it does not make Null a
runtime `Value`. Do not substitute zero, NaN, an empty branch, or an error for
a Null item.

## Node contracts

### Clean Tree

- The current native node exposes the tree and an explicit empty-branch switch.
- With the switch off, it returns the input tree unchanged.
- With the switch on, it removes only existing branches whose item vector has
  length zero. Non-empty branch payloads and their paths are retained.
- Null-item and invalid-Goo switches are not implemented in the current native
  value model. The node must not pretend that an empty branch is a Null item.

### Prune Tree

- Selects whole branches by item count using inclusive minimum and maximum
  bounds. A maximum of 0 means no upper bound.
- A minimum of 0 deliberately admits explicit empty branches. The default
  minimum of 1 excludes them.
- Retained branch paths, item values, and within-branch order are preserved;
  branches outside the requested range are intentionally removed.
- An absent path is not synthesized. Prune Tree is not a Null or invalid-item
  filter.

## Fixture coverage

`tests/clean_prune_tree_contract.rs` checks the generic slot tags and the
composition boundary that was not covered by the existing isolated tests:
`Prune Tree(min=0,max=1)` retains explicit empty branches and a valid zero,
then `Clean Tree` removes only the explicit empty branches when requested.
It also checks the inclusive one-item maximum, sparse path preservation, and
the branchless empty-tree case and a single explicit empty branch.

Existing coverage remains authoritative for the isolated Clean Tree graph
boundary (#1264, still a separate open Draft at audit time) and Prune Tree
bounds / legacy project compatibility (#201, merged). This PR does not edit
those PRs or their files.

## Public references and limits

- [GH1 GH_Structure API](https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.data.gh-structure-1/)
- [GH1 IGH_Goo validity](https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.types.igh-goo/)
- [GH1 Clean Tree component reference](https://grasshopperdocs.com/components/grasshoppersets/cleanTree.html)
- [GH1 Prune Tree component reference](https://grasshopperdocs.com/components/grasshoppersets/pruneTree.html)

These references support the conceptual distinction between branch topology,
item slots, invalid values, and branch-count filters. Exact behavior on a
specific GH build, including invalid-item handling and null placeholders, has
not been captured in a live runtime fixture.

No Data Tree internal representation, generic matching/evaluator, type
conversion, persistence codec, or saved-project schema is changed.
