# Tree Branch / Tree Item node-local contract

## Scope

This change is limited to the existing TreeBranch and TreeItem adapters. It does not change Tree storage (BTreeMap<Path, Vec<Value>>), NodeKind IDs, graph persistence, port IDs, Data Tree matching, or the shared evaluator. The new selector logic is local to these two nodes.

## Grasshopper reference surface

- [Tree Branch component](https://grasshopperdocs.com/components/grasshoppersets/treeBranch.html): Tree + Path -> Branch.
- [Tree Item component](https://grasshopperdocs.com/components/grasshoppersets/treeItem.html): Tree + Path + Index + Wrap -> Element.
- [McNeel advanced data structures guide, §3.3–3.4](https://developer.rhino3d.com/guides/grasshopper/gh-algorithms-and-data-structures/advanced-data-structures/): branch/item addressing, sparse tree structure and Longest-style matching by repeating the last item.
- [Grasshopper DataTree API](https://developer.rhino3d.com/api/gh1/type/grasshopper.datatree-1/): path-based branch access and path/index item access.
- [Multiple Path and Index walkthrough](https://iarchway.com/en/tree_item/): examples selecting more than one Path and more than one Index. This is a community tutorial, not a native GH runtime oracle.

## NODES selector encoding and behavior

The current model does not have a distinct runtime Path value. The existing numeric Path input is retained:

- One Path-input branch whose values are [2, 7] selects {2;7}.
- Multiple Path-input branches each represent one requested path. Their branch keys may be sparse; selector branches are read in sorted tree order.
- Path components must be finite, whole, nonnegative signed-32-bit integers; path depth remains 1–32.
- The selected source path is preserved in the output. No renumbering or path creation occurs.

Tree Branch extracts each requested branch. A source branch that exists but is empty remains present and empty. A missing requested path is an atomic error that identifies the requested path, not an empty branch or a partial success. Repeated requests for the same path append that branch's items again to the unique output path in selector order. An empty branch of the numeric selector contains no requested Path and is skipped by Tree Branch, preserving the former single-path adapter's behavior when empty neighbors were present. A selector with no populated branches is still an error. Tree Item's existing selector behavior is unchanged by this follow-up.

Tree Item supports multiple Index values as well as multiple Path values. Path and Index selectors use node-local Longest matching: the shorter selector list repeats its last value. A single Index therefore broadcasts over multiple paths; multiple indices against one path produce multiple items in that output branch. Output branches retain the selected source paths. Duplicate selected paths append items in selector order.

The added Wrap input follows the public component's input contract:

- 0 (default): no wrapping; negative or out-of-range indices return an error.
- 1: wrap indices with Euclidean modulo, so -1 selects the final item and len selects item zero.
- The bounded integer input range is -MAX_ITEMS..=MAX_ITEMS. This is an NODES safety limit, not a claim that GH1 uses the same numeric cap.
- Existing direct three-input run_tree(TreeItem) callers remain accepted and behave as Wrap=0. Existing saved graphs that do not contain a Wrap wire receive the new default.

A missing branch and an existing empty branch remain distinct. Tree Item returns an error for either a missing branch or an empty branch because no element can be selected; Tree Branch preserves an existing empty branch.

All inputs and outputs retain the existing topology/weight limits. Cancellation is checked during selector parsing and before cloning output values. An error or cancellation discards the local, partially assembled result.

## Fixtures

tests/tree_extraction_nodes.rs covers:

- Sparse target paths and sparse selector-branch addresses.
- Multiple paths, multiple indices, Longest repetition and preserved output paths.
- Duplicate path requests, empty source branches and missing branches.
- Empty path selectors, missing indices, fractional indices and empty item branches.
- Negative and positive out-of-range indices with Wrap disabled/enabled.
- The legacy three-input direct adapter and graph-level default/connected Wrap behavior.

## Compatibility limitations

The public component catalog documents the four Tree Item inputs, but does not publish all matching defaults or every error edge. The multiple-path walkthrough is community documentation. No licensed Grasshopper runtime was available for differential execution in this task; the fixtures are independent expected-value contracts, not a claim of native GH runtime equivalence. In particular, exact GH behavior for duplicate paths and mixed-depth Path input should still be checked in a native GH1 session.

## Tree Branch follow-up: independent saved-graph and boundary fixture

`tests/tree_branch_local_contract.rs` exercises the actual legacy graph/evaluator and native project decode using literal expected trees with mixed-depth source paths, prefix neighbors, sparse/reordered selectors, explicit empty source and selector branches, and duplicate requests. Direct adapter cases check missing-path atomicity, all-empty/branchless selectors, numeric path boundaries and expansion limits. These expectations are NODES contracts: no native Grasshopper execution was performed.

The [McNeel Branch(GH_Path) API](https://developer.rhino3d.com/api/grasshopper/html/M_Grasshopper_DataTree_1_Branch.htm) and [PathExists API](https://developer.rhino3d.com/api/grasshopper/html/M_Grasshopper_DataTree_1_PathExists.htm) distinguish lookup by exact path from existence. [McNeel forum examples](https://discourse.mcneel.com/t/exclude-one-branch-at-a-time/124258/5) illustrate Maintain Paths and repeated selection versus Renumber Paths. This is community evidence, not a formal guarantee for missing/empty paths. Renumber is out of scope; native GH Path values are not provided by the numeric NODES adapter. This follow-up stacks on #1558 and does not reimplement its extraction or alter Item Index, Tree Item behavior, common evaluation, matching or persistence.
