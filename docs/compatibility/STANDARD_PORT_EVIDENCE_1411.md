# Standard port evidence and missing Sets/Tree output contracts

Refs #1046, #1410, #1411, #400, #401, #696 (partial; do not close).
Baseline main: `29305e2b9b9015ac1143966cab004438eed03623`.

## Report

Run from a clean checkout (PowerShell or bash, replace SHA with the exact
checked-out revision):

```
cargo run --locked --example coverage_inventory -- --standard-ports --source-revision FULL_SHA
cargo test --locked --example coverage_inventory
cargo test --locked --test gh_tree_output_contracts_1410
```

The ordinary registry exporter is extended to schema 3; its legacy `outputs`
array is unchanged and `experimental_outputs` lists the actual declared
endpoint prototype (including NODES extensions), not normal canvas access or
GH order. Do not use the old checked-in 299-node JSON as a current registry.
The combined report includes every compiled registry row, all GH1 curated
candidates plus 25 focused public-spec entries, and all 1,419 GH2 official
index entries (2026-11-25, 9.3.26329.6001). GH2 curated data joins by exact
public ID only. Unmatched GH2 curated rows are kept separate. No automatic
name-based GH1-to-GH2 mapping and no coverage percentage.

The focused GH1 overlay records ordered nicknames/types, actual mapped
legacy/prototype IDs, node-local contracts, staged and blocked outputs,
reference URL, fixture status and ordinary GUI status. Unknown is not zero.
It is a supplement to, not a competing replacement for, #948 and #1000.
Negative tests intentionally mutate type, order, ID and evidence status.
A full GH1 SDK inventory and full GH2 port metadata are not yet captured;
GH1 exact builds/GUIDs and unreviewed metadata remain null.

## Local implementation

- Create Set S/M: use the existing distinct-set kernel and bounded Member
  Index kernel; mapping indices are per branch in input item order. Empty
  branches remain explicit, a branchless tree remains branchless, unsupported
  values/cancellation fail the pair atomically. This is node-local, not
  native multi-port wiring. Main supports finite numbers and points.
  Existing membership comparison cap applies; no new hash/equality kernel.
- Tree Statistics P/L/C: ordered typed Path metadata, per-branch lengths and
  branch count from existing topology. C is the number of paths/branches;
  the local `branch_count` includes explicitly empty branches. `item_count`
  is separately reported as the sum of all branch lengths, an additional
  local diagnostic rather than a fourth GH1 port. No counterfeit runtime
  Path Value.
- Statistics reserves path/length capacity from branch count and collects
  aligned outputs without an intermediate `(Path, length)` vector or payload
  clones. The source Tree remains unchanged. Existing bounds stay in force:
  at most 16,384 branches/items and path depth 32; invalid topology is rejected.
- Explode Tree: borrow ordered branches with original path identity,
  including empty branches. No new dynamic port IDs or persisted connections.

Fixtures independently assert sparse/mixed-depth paths, duplicates, type,
empty/absent distinction, branch/item counts at the existing capacity limits,
maximum valid and rejected over-depth paths, mid-enumeration cancellation and
malformed path rejection. They do not assert an exact GH runtime output path,
tie order or missing-value policy.

## Ownership and verification

#1119 grouped outputs, #1232 Dispatch, #1235 Sift, #1236 Sort, #1237 List Item,
#1006 set index, #686/#1004/#1008 Text, #687/#1105 Path/Null and #1150/#1262
numeric Boolean remain separate; no modifications to their branches.
#1353 is an issue, not an existing PR. Shared graph/evaluation/persistence,
input editor and geometry kernels untouched. Geometry categories are audit
only. Text, Boolean, native Path/Null and ordinary GUI integration remain
blocked on the existing work and are not marked complete.

At audit, exact-head Check runs on #1119, #1232, #1235, #1236, #1237, #1006,
#1105, #948 and #1000 had failed; #687 was cancelled and #686 returned
no PR-triggered run. This is not a statement about other heads or failure
causes. No Rhino/GH or local Rust toolchain available; candidate CI must
be examined separately. No actual GH runtime comparisons claimed.
