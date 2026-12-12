# Sort List — public contract and verification scope

Base main: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`. Issue #1046 (partial). Existing PR #1119 owns the grouped standard-output registry; its inspected head eaf6eb3ec2c86168b9723c85e55d352d0910a7ac already computes K/A for the legacy SetSortByKeys alias but does not support optional A or additional lists. This separate node-local extension is intended to be delegated to by that integration, not a parallel sorting engine. No changes to its branch, shared Data Tree, legacy sort functions, graph engine, node IDs, UI, or file format.

## Public evidence

- [Grasshopper Docs: Sort List](https://grasshopperdocs.com/components/grasshoppersets/sortList.html): numeric K, optional generic A, matching outputs K/A.
- [McNeel developer guide: Data Sorting](https://developer.rhino3d.com/guides/grasshopper/gh-algorithms-and-data-structures/algorithms-data/): numeric ascending order and synchronous geometry sorting.
- [David Rutten: synchronous sorting](https://www.grasshopper3d.com/forum/topics/sorting-using-keys-values-aka-synchronous-sorting): extra paired ports share the K permutation.
- [McNeel forum: unequal lengths](https://discourse.mcneel.com/t/sort-list-error-cant-be-fixed/106644): reports an error, not padding or truncation.
- [McNeel forum: ties](https://discourse.mcneel.com/t/sort-list-bug/205168): community observation that equal numeric keys do not have a guaranteed input order. Not a normative tie algorithm.
- [Grasshopper Docs: Sort Text](https://grasshopperdocs.com/components/grasshoppersets/sortText.html): separate text/culture sorting component.

## Decisions and limitations

K is finite numeric only, ascending. A and every additional connected value lane receive precisely one shared existing numeric permutation. Values are never compared. Missing optional slots return an empty output tree, distinct from connected empty branches; a connected length mismatch is atomic failure. All matched empty branches are retained. Branch matching uses the existing NODES ordinal/depth policy; no new matching, per-item padding, independent sort, descending switch, text/natural/culture sort, or tie-break by payload.

The existing stable equal-key order, including signed zeros, is retained for compatibility with NODES SetSortByKeys. GH does not publicly promise stability; no exact GH tie sequence is asserted. Exact GH empty/absent branch topology and text-to-number casting require runtime fixtures. NODES Value/DataType have no native text variant; do not encode text as numeric IDs or invent a lexical/mixed comparator. Tests exercise numeric and unsupported nonnumeric keys, not native strings; real text input/value comparison is blocked by the type model. A native string-valued payload, once available, should be moved without comparison. The existing separate key-only SortList is not changed (its signed-zero total order is a historical difference).

The current public Rust node-local entry point returns ordered trees K/A/B/... (default A is present but empty when unconnected). It has a safety cap of 63 value slots consistent with the existing 64-input matcher and existing item/weight limits. The current production graph still has single-output SortList/SetSortByKeys; this change alone does not make dynamic ports routable. #1119 and the native graph/evaluator migration (#1042/#1043) must integrate this API, preserve old endpoints and independently verify saved and actual Grasshopper graphs. Do not mark #1046 complete or merge this unverified draft.

## Tests and CI

`cargo test --locked --test sort_list_public_contract` uses independently written literal expected values, not the production sort as oracle. Includes key-only, A/B/C synchronous lists, heterogeneous payloads, duplicates/signed zero, sparse and empty branches, omitted slots, shorter/longer lists, later-branch errors, invalid keys, input count and cancellation. Existing Check workflow triggers on develop/** pushes, verifies checkout equals GITHUB_SHA and runs fmt/check/strict Clippy/all-target tests on Linux and all-target tests on Windows. PR Check may instead checkout the synthetic merge SHA; track branch push head and PR candidate separately. The existing push Check was cancelled when the PR Check started (shared concurrency group). A separate Sort List exact head workflow checks out the actual PR head SHA explicitly and verifies it before fmt/check/strict Clippy/focused tests; the full Check remains responsible for merge-candidate and Windows validation. No existing workflow rewrite or new dependency. Local Cargo/rustfmt unavailable; direct Git DNS failed. No checks or GH runtime comparison claimed successful until exact-SHA evidence is obtained.
