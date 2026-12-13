# Indexed list edits: GH1 contract audit

Audit base: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`.
Scope: Insert Items, Replace Items, Cull Index (the standard GH equivalent
of remove-by-index). This is an independent test-only handoff, not a second
implementation of the list kernels.

## Public evidence

- [Insert Items component](https://grasshopperdocs.com/components/grasshoppersets/insertItems.html):
  list, items, indices, Wrap; absent items insert nulls.
- [Replace Items component](https://grasshopperdocs.com/components/grasshoppersets/replaceItems.html):
  the same inputs; absent replacement items insert nulls.
- [Cull Index component](https://grasshopperdocs.com/components/grasshoppersets/cullIndex.html):
  list, indices, Wrap; removes indexed items.
- [David Rutten, 2017-09-01](https://www.grasshopper3d.com/forum/topics/insert-item-into-the-list-bug?commentId=2985220%3AComment%3A1807275):
  unwrapped insertion accepts the original gap range 0 through length,
  and processing does not re-interpret later indices against the growing list.
  Repeated insertion at the original length appends multiple items.
- [David Rutten, 2019-06-08](https://discourse.mcneel.com/t/insert-items-not-behaving-as-expected/84487/5):
  removing indices 0 and 3 from A,B,C,D,E,F yields B,C,E,F;
  inserting x,y at 0 and 3 then yields x,B,C,E,y,F.

## Findings

| Contract | Audit-base source inspection | Evidence status |
| --- | --- | --- |
| Insert: multiple distinct indices | BTreeMap groups edits by original gap, then walks input once | Matches developer explanation; executable literal oracle added |
| Insert: append at length | Accepted | Documented by developer |
| Insert: same index | Payloads kept in input order | NODES regression, GH exact tie order unverified |
| Insert: Wrap | No wrap input; nonnegative indices only | Confirmed interface gap; #1003 adds a port |
| Insert: Wrap modulus at append boundary | Not available | Exact GH modulus and negative-index boundary still need native fixture; do not infer from #1003 |
| Replace: multiple distinct indices | Edits original slots | Matches component purpose |
| Replace: same index and wrap aliases | Last edit wins | NODES regression; native GH collision order unverified |
| Cull: multiple indices | Set of indices, survivor order preserved | Matches component purpose; duplicate and wrap alias tests added |
| Replace/Cull: Wrap | Euclidean remainder of original length | Public Wrap interface; exact extreme-index behavior unverified |
| Out of range, Wrap off | Entire adapter returns Err for nonempty input | NODES error policy; GH warning/partial-result policy not certified |
| Noninteger/nonfinite indices | Existing adapter rejects before cast | NODES safety contract, not GH implicit-conversion parity |
| Payload count differs | Repeat last for missing values, ignore extra values | NODES regression only; GH data matching unverified |
| Missing insert/replace payload | Error when edit indices exist | Public GH docs specify null items; model::Value has no Null variant on base |

These conclusions are from inspection, not a native Rhino/Grasshopper run.
The independent tests use literal expected arrays rather than a second
implementation of the algorithm. Existing tests already cover zero edits,
empty branches, missing payload errors, and sparse save/reload.

## Coordination

- #1003 explicitly rewrites all three adapters in src/data_tree_nodes.rs and
  introduces src/gh_nodes/list_ops.rs. It also adds Insert Wrap while
  retaining the old direct three-input call. Do not submit a competing
  product implementation. The new tests retain the old direct call and
  can be applied to that candidate.
- #604 owns the missing-target-branch Insert case; no evaluator change.
- #1207 changes single-output list adapters including Shift/Sub List;
  do not modify that code.
- Shared Data Tree, Shift List, Sub List, Dispatch, codec and product code
  are unchanged. Null support is a prerequisite owned outside this scope.

## Reproduction and acceptance

```sh
cargo test --locked --test indexed_list_edit_contracts
cargo test --locked --test indexed_list_edit_contracts public_insert_wrap_accepts_outside_indices -- --ignored
```

The second command intentionally reproduces the missing Wrap interface on
the audit base. It is ignored in normal CI and must NOT be counted as a
passing compatibility case. Re-run and enable it when the port lands.
The exact GH tie order, payload mismatch, null behavior, and Wrap
modulus (including -1, length, length+1, empty and singleton targets)
require actual GH1 fixtures. Capture values, order and diagnostics before
changing those policies.

Quality gates: cargo fmt --all -- --check; cargo check --all-targets --locked;
cargo clippy --all-targets --locked -- -D warnings; cargo test --all-targets --locked.
The existing Check workflow runs on develop/** pushes and pull requests.
Push checkout is the head SHA; PR checkout is the synthetic merge SHA.
Record both separately, and never infer head validation from a passing
merge-only run. The authoring environment has no Rust toolchain or direct
GitHub clone access; no executed Rust result is claimed here.
