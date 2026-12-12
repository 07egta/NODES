# Search node contract: Item Index vs Member Index

Inspected main: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`.

## Public Grasshopper 1 sources

- [Item Index ports and missing-item sentinel](https://grasshopperdocs.com/components/grasshoppersets/itemIndex.html): one integer output, -1 on miss.
- [Member Index ports](https://grasshopperdocs.com/components/grasshoppersets/memberIndex.html): integer indices and occurrence count (I, N).
- [David Rutten, McNeel forum, 2016](https://discourse.mcneel.com/t/item-index-always-returns-1/33927) and [2012 explanation](https://www.grasshopper3d.com/forum/topics/list-searching-1?commentId=2985220%3AComment%3A716528): Item Index uses object identity, while Member Index compares simple values (including text, numbers and points, not general curves/meshes).
- [McNeel forum, 2023](https://discourse.mcneel.com/t/item-index-not-finding-result/166993): the identity/value distinction remains relevant.

These sources do not specify every mixed-type comparison, output path, repeated-query ordering, string collation or the exact Member Index I output for missing values. No native GH runtime was used.

## Current NODES vs GH

| Contract | NODES on inspected main | GH evidence/status |
| --- | --- | --- |
| Item Index | No distinct NodeKind; keyword alias on MemberIndex | Reference identity; -1 on miss |
| Member Index | Structural Value equality, zero-based list positions; concatenates each query's matches in ascending list order | Value equality for simple types; exact path/order requires native fixture |
| Duplicate values | All occurrences for each query; repeated queries repeat hits | Multiple indices and count documented |
| Missing query | No emitted indices; no placeholder or grouping | Zero occurrences logically, I representation requires native fixture |
| Count | No count output in legacy or experimental declared ports | N is separate integer output |
| Integer vs Number | Both collapse to f64 Number; integer slider setting is not runtime identity/type | Mixed GH_Integer/GH_Number matching unverified |
| Text / Boolean | No separate Value variants; cannot run corresponding native inputs | Simple types supported; exact coercion/case rules unverified |
| Complex geometry | Structural equality supported subject to work/output budgets | Not GH general complex geometry equality |
| Item identity | Inline scalars and points have no persistent identity; Arc payloads are not general GH identity | Must not use temporary Rust addresses or pretend value equality is identity |

Source locations: `src/model.rs` (NodeKind and Value), `src/data_tree_nodes.rs` (MEMBER spec and run_list), `src/node_access.rs` (member list access), `src/multi_port.rs` (declared_outputs).

## Fixtures for a native GH1 capture

Expected positions below are independent hand-calculated simple-value cases; exact output tree paths and unverified details must be captured, not fabricated.

| Case | List / set | Query | Expected / capture |
| --- | --- | --- | --- |
| Member duplicate | 8,3,8,5,3,8 | 8 | indices 0,2,5; count 3 |
| Member miss | 8,3,8,5,3,8 | 99 | count 0; capture I (empty/sentinel) and path |
| Member query sequence | 8,3,8,5,3,8 | 3,99,8,3,5 | per-query positions [1,4],[],[0,2,5],[1,4],[3]; counts 2,0,3,2,1; capture actual grouping |
| Item independent value | text A from one source | same text A independently constructed | -1 (developer-documented identity semantics) |
| Item same object | distinct equal-valued items at 0 and 2 | extract item at 2 via List Item, preserve identity | 2 if GH retains same wrapper; capture actual wiring behavior |
| Item miss | A,B | independent C | -1 |
| Member mixed numbers | GH_Integer 2, GH_Number 2.0, GH_Number 2.25 | each typed 2 and 2.25 | capture equality/coercion and count |
| Member text | A,a,A,empty string,space, Unicode composed/decomposed forms | each independently supplied | capture case/whitespace/Unicode and empty-string treatment |
| Member numeric-looking text | GH_String "2", GH_Integer 2, GH_Number 2.0 | each type separately | capture coercion; do not assume stringification |
| Empty inputs | empty list, empty query list, explicit empty branch | independent simple member | capture runtime warnings, indices, counts and paths |
| Same object repeated | same exact source instance at positions 0 and 2 | same instance | capture Item Index tie selection |

Use the exact GH1 build/version, a saved GH/GHX definition, both output ports' full paths/items/types, and runtime messages. Distinguish missing input from explicit empty data. Keep the original reference wires for identity cases; converting text through a panel can create another wrapper.

## Scope and validation

PR [#1006](https://github.com/07egta/NODES/pull/1006) owns the Member Index search kernel and shared Sets work; its inspected head `d102961150b6f2db356bfac38516e3afc512ffa0` has Check run [47783112105](https://github.com/07egta/NODES/actions/runs/47783112105) failing formatting; subsequent quality gates were skipped. It is not proof for this branch. #1003 owns list edits. This change only clarifies the existing MEMBER description, preserving its search alias for discoverability, and adds public-adapter tests rather than a second kernel. It does not change shared conversion, set algebra, Data Tree evaluation, port model or serialized IDs. No unsupported identity or string behavior is emulated.

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --test member_index_adapter_contract
cargo test --all-targets --locked
```

Rust and direct Git transport are not available in the authoring environment. CI must be inspected against the actual PR head; no local compile, formatting, native Grasshopper parity or test-pass claim. Count and stable per-item identity require coordination with the respective multi-output and value-model owners. The fixture captures the supported adapter projection, not the missing GH behaviors.
