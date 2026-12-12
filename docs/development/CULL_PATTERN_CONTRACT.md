# Cull Pattern compatibility contract

Audit base: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5` (main).
Scope: single-output `NodeKind::CullPattern`, not Cull Index, Cull Nth,
Dispatch, Sift Pattern, the evaluator, or shared Data Tree matching.

## Public references

- [Grasshopper Docs: Cull Pattern](https://grasshopperdocs.com/components/grasshoppersets/cullPattern.html):
  generic data list, Boolean mask, generic data list output.
- [Grasshopper Primer: component index](https://modelab.gitbooks.io/grasshopper-primer/content/appendix/A-1/0_index-of-components.html):
  the bit mask repeats through all input items.
- [Parametric by Design: filter lists](https://parametricbydesign.com/grasshopper/how-tos/filter-lists/):
  when the input list is longer than its mask, the mask repeats.
- [Hopific: Cull Pattern](https://hopific.com/cull-pattern-in-grasshopper/):
  true keeps, false removes; describes the default false/false/true/true mask.

## Contract matrix

| Case | Expected | Evidence |
| --- | --- | --- |
| Equal nonempty lengths | True keeps, false removes | Public examples |
| Shorter nonempty mask | Repeat from its first item; include partial final period | Public description |
| Longer nonempty mask | Process only the data length; no padded or duplicated items | Derived from filtering contract; GH runtime unverified |
| Unsorted/repeated/generic data | Retain original relative order, multiplicity, and type | Derived from filtering contract |
| All true / all false | Entire input / empty output | Derived from Boolean semantics |
| Empty data | Empty output | NODES contract; GH runtime unverified |
| Explicit empty mask | Empty output, no modulo by zero | Existing NODES contract; GH runtime warning/output topology unverified |
| Finite numeric mask | Zero (including signed zero) is false; other finite values are true | NODES representation only |
| Invalid mask | Reject nonnumeric or nonfinite values for nonempty data | Existing NODES contract, not GH cast parity |
| Sparse same-path branches | Restart each mask per branch; retain explicit empty paths | Existing NODES evaluator contract, not general GH tree parity |
| Unconnected default | NODES singleton 1 differs from documented GH false/false/true/true | Gap; do not silently change legacy project behavior |

## Main audit and coordination

At the pinned SHA, `src/gh_nodes.rs` implements all nonempty Boolean-mask
selection cases above, including the empty-mask guard. `Value::number`
rejects nonfinite/nonnumeric mask items; `src/node_access.rs` declares
the mask input as List. No native Boolean runtime variant exists on this
base. The exact empty-mask GH diagnostic, unused invalid tail casting, and
unconnected-default migration need independent GH runtime evidence.

Open draft #1003 already replaces this exact Cull Pattern kernel with
a cancellation-aware linear mask traversal and exact output reservation.
Its observed head `19530fe635e0a0e15303111d0623617f3d82b189` has a failed
Check run (47783327240), so it is not a validated baseline. Open #1207
also edits adjacent single-output list operations but does not own a
Cull Pattern hunk. #1119 owns grouped multi-output components.
This PR is deliberately independent: only new test and documentation files.
No alternative production implementation or unmerged dependency is introduced.

The new tests use fixed literal expected values, not the implementation
or Dispatch as an oracle. Run them unchanged against main and any
reconciled #1003 candidate. The graph test uses identical sparse input
paths to avoid specifying general branch matching.

## Reproduction and acceptance

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --test cull_pattern_contract
cargo test --all-targets --locked
```

Use the repository's existing Check workflow. Pull-request CI checks
out the generated merge SHA; distinguish that checkout from the PR
head SHA when recording results. A queued/skipped/cancelled check or
a success on an earlier commit is not a pass. No local Rust toolchain
or reachable Git clone was available during authoring; no native
Grasshopper execution or local Rust test execution is claimed.
