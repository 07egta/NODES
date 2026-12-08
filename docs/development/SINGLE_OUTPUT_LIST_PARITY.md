# List operation parity and Split List boundaries

Base audit: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`.
This is a narrow correctness alternative to the overlapping, broader #1003
draft, not a prerequisite to merge both implementations. Reconcile its
`src/gh_nodes.rs` hunks explicitly if the performance work is retained.
Dispatch, Partition List, Shift List behavior, output-port registration,
evaluator Data Tree matching and serialization format are unchanged by this
increment.

## Public references

- [Reverse List](https://grasshopperdocs.com/components/grasshoppersets/reverseList.html)
- [List Length](https://grasshopperdocs.com/components/grasshoppersets/listLength.html)
- [Sub List](https://grasshopperdocs.com/components/grasshoppersets/subList.html)
- [Split List](https://grasshopperdocs.com/components/grasshoppersets/splitList.html)
- [Rhino developer guide: Grasshopper list operations](https://developer.rhino3d.com/guides/grasshopper/gh-algorithms-and-data-structures/data-structures/)
- [GH1 integer input type](https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.types.gh-integer/)
- [McNeel discussion: negative Split List indices](https://discourse.mcneel.com/t/wish-negative-index-input-for-split-list/92605)

## Reverse List and List Length

Reverse List reverses the order while preserving generic payloads.
List Length returns the number of items in each evaluated branch; an empty
branch has length zero. Fixed expected values cover empty, singleton, mixed
Number/Point payloads, and saved-graph sparse/empty branch preservation.

GH1 List Length declares an Integer output. NODES currently has no distinct
Integer `DataType` or `Value` variant, so the count is represented as
`Value::Number(f64)`. It is exact under the current per-branch item cap, but
the native output type identity is a known compatibility gap. Introducing a
new Integer type would be a broader core type-system change and is not part
of this local list-operation patch.

## Sub List

GH1 Sub List exposes List, Domain and Wrap inputs, and List plus Index
outputs. NODES intentionally retains its established start/count interface
and one List output; this PR adds an optional Wrap input with default false.
Nonwrapped extraction intersects the requested half-open interval
[start, start+count) with the valid list range. Wrapped extraction uses
Euclidean index wrapping and is bounded by MAX_ITEMS. Negative starts,
empty/singleton lists, zero count, oversized counts and non-finite/fractional
settings have independent expected-value tests.

This is not a claim of full GH1 parity: Domain endpoints/reversed domains,
the separate Index output, Null propagation and exact GH warnings remain
unverified. These require the missing native Domain/multi-output contracts
or a live GH oracle.

## Split List

GH1 Split List accepts a generic List and an integer index. Output A contains
items before the index; output B begins with the item at the index. Thus
index 0 produces empty A/full B, and index equal to the list length produces
full A/empty B. NODES' local policy clamps an index beyond the branch length
to the end; the public component page does not specify the exact out-of-range
warning/result, so this clamp is not claimed as verified GH1 behavior.

Current main has two legacy one-output aliases, SetSplitHead and SetSplitTail,
rather than one graph-routable A/B component. This increment validates their
index as a nonnegative, finite, integral GH1 Int32 value before conversion.
Negative, fractional, non-finite, missing, non-number and above-Int32 values
return an error instead of silently saturating during an `as usize` cast.
Negative Split List indices are not described as tail-relative by the public
GH1 component contract; community discussion indicates they are unsupported,
but the exact native diagnostic is unverified. An index at or beyond the
branch length is safely clamped by the existing `data_tree::split_list`
helper. The helper preserves item order and payloads. No wrap behavior is
added to Split List.

The grouped A/B node-local adapter and its sparse/empty-branch fixtures are
already staged in [#1119](https://github.com/07egta/NODES/pull/1119); it is
not yet graph-routable on main. This PR does not add output-port routing or
change evaluator Data Tree matching. The exact GH1 negative-index diagnostic
and implicit numeric-cast behavior are not certified; rejection is the
explicit NODES safety policy.

## Overlapping work

- #1003 is the broader performance alternative and touches the same list
  implementation area. Do not merge #1003 and this PR without reconciling
  their `src/gh_nodes.rs` and list-operation changes.
- #1119 owns the grouped Split List A/B adapter. Keep its graph/evaluator
  integration separate; this PR covers the existing single-output aliases.

## Verification

Fixed expected values (not copied from the implementation) in
`tests/single_output_list_parity.rs` and
`tests/split_list_boundary_contract.rs` exercise the public adapters and
saved-graph branch paths. The normal Check workflow runs all targets.
Run:

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --test single_output_list_parity
cargo test --locked --test split_list_boundary_contract
cargo test --all-targets --locked
```

The authoring environment cannot run Rust or Rhino. Do not treat submitted
tests or a queued run as passed; verify the current head-associated Check
run and distinguish its PR merge checkout SHA from the branch head.
