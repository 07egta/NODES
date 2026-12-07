# Single-output list parity

Base audit: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`.
This is a narrow correctness alternative to the overlapping, broader #1003
draft, not a prerequisite to merge both implementations. Reconcile its
`src/gh_nodes.rs` hunks explicitly if the performance work is retained.
Dispatch, Split List, output-port contracts, shared tree matching and
serialization format are out of scope.

## Public references

- https://developer.rhino3d.com/guides/grasshopper/gh-algorithms-and-data-structures/data-structures/
- https://modelab.gitbooks.io/grasshopper-primer/content/1-foundations/1-4/6_list-management.html
- https://discourse.mcneel.com/t/shift-list-reversal/194319
- https://grasshopperdocs.com/components/grasshoppersets/listItem.html
- https://grasshopperdocs.com/components/grasshoppersets/subList.html
- https://grasshopperdocs.com/components/grasshoppersets/reverseList.html
- https://grasshopperdocs.com/components/grasshoppersets/listLength.html

Positive Shift removes/moves the first items to the end; negative Shift
removes/moves the last items to the beginning. With wrap, use modulo branch
length. Reverse keeps generic payloads intact; Length is the item count.
List Item wraps negative indices only when wrap is enabled. Unwrapped
invalid indices return an explicit NODES error (not a GH Null).

GH Sub List uses an index Domain, wrap, and separate List/Index outputs.
NODES retains its existing start/count representation and List-only output;
the optional wrap setting is appended with default false to preserve old
projects. A nonwrapped request intersects [start, start+count) with the
valid index range; wrapped requests may repeat indices. Negative starts,
empty branches, zero count, and oversized counts are tested. Exact GH
behavior for reversed/fractional domains, Null, and invalid-index warnings
requires a live GH comparison; these are not asserted as parity. Strict
integer input and the existing graph item limit are NODES safety choices.
Valid existing nonnegative integer start/count inputs are unchanged.

The earlier #1003 proposal clamps negative unwrapped starts before adding
count. This narrow alternative clips the requested interval instead, which
avoids including positions the caller did not request. This is an explicit
NODES choice, not a certified GH1 result.

## Verification

Fixed expected values (not copied from the implementation) in
`tests/single_output_list_parity.rs` exercise the public adapter and
saved-graph evaluation. The normal Check workflow runs all targets.
Run:

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --test single_output_list_parity
cargo test --all-targets --locked
```

The authoring environment cannot run Rust or Rhino. Do not treat submitted
tests or a queued run as passed; verify the current head-associated Check
run and distinguish its PR merge checkout SHA from the branch head.
