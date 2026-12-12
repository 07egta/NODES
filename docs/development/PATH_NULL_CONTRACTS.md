# Path and Null component contracts (#401)

Base: b6adb9e7688104acc1971ac87c617ca8b9fc0699 (main).
Independent of unmerged PR #687. Also inspected #829 (matching), #865
(conformance) and #972 (storage). This increment does not edit their files
except the shared module declaration in lib.rs. No graph matching, GH parser,
general list/string operations, runtime Value/DataType variants or project
schema changes.

## Sources and exact scope

- [GH1 GH_Path](https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.data.gh-path/)
  and [Valid](https://developer.rhino3d.com/api/grasshopper/html/Properties_T_Grasshopper_Kernel_Data_GH_Path.htm):
  empty and negative-index paths are invalid. NODES also retains depth 32.
- [Construct Path](https://grasshopperdocs.com/components/grasshoppersets/constructPath.html):
  list of integer indices produces one path item.
- [Path Compare](https://grasshopperdocs.com/components/grasshoppersets/pathCompare.html)
  takes a path and a **text mask**, not two paths for equality. [Rutten's
  explanation](https://discourse.mcneel.com/t/datatree-rule-notation/75994)
  documents zero-or-more indices for * and exactly one for ?. Reuse the
  existing GH1 path-only mask parser/DP. Legacy Split Tree remains unchanged.
- [Replace Paths](https://grasshopperdocs.com/components/grasshoppersets/replacePaths.html):
  search masks and destination paths, not ordinal branch renaming.
  [GH_Structure.ReplacePath](https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.data.igh-structure/)
  describes appending to an existing destination for the single SDK method.
  This multi-rule API uses the existing NODES remap builder's original
  lexicographic source ordering. It is **not** a claim of exact component
  collision order. First matching rule wins, simultaneous (not cascading)
  replacement, unmatched paths untouched; precedence, maximum 32 rules,
  collision ordering and strict invalid-rule errors are NODES choices.
  Range/expression/item selector masks are not implemented.
- [DataTree](https://developer.rhino3d.com/api/gh1/type/grasshopper.datatree-1/)
  counts null items and distinguishes absent locations; [Clean Tree](https://grasshopperdocs.com/components/grasshoppersets/cleanTree.html)
  controls invalid and empty removal separately; [Replace Nulls](https://grasshopperdocs.com/components/grasshoppersets/replaceNulls.html)
  includes a replacement count. Null/invalid predicates are explicit,
  not inferred from payload emptiness or zero.

## APIs and integration

`path_null::construct_paths` returns one typed Path per nonempty input branch
and retains explicitly empty branches. An empty sequence is not a valid Path.
`path_null::path_compare` and `replace_paths` operate on existing Path/Tree.
The latter validates all masks and destination paths, even unmatched ones;
the existing bounded remap builder checks weights before cloning.

`slot_at` reuses Slot::Missing / Slot::Null / Slot::Item. The optional branch
slice distinguishes absent branch from present empty branch. A null is a
present item classified by the caller, not an absent position; no fabricated
sentinel in Value is used. `null_flags`, `clean_tree` and
`replace_nulls_in_branch` use predicates and return references (or flags),
allowing a future Value::Null implementation to adapt them directly without
another graph value representation. The latter is a per-branch primitive;
it does not change the matching scheduler. It uses position/last-item
replacement and errors if a required replacement is absent or itself invalid
according to the predicate. This alignment is NODES policy, not verified GH1
behavior. A replacement count is returned separately. Output materialization
by a graph adapter must check the native weight limit; no geometry is copied
here. All operations enforce bounded item/branch counts or existing topology
limits and poll cancellation.

## Verification and remaining work

Eight integration test functions cover constructor boundaries, explicit
empty/missing, mask examples, simultaneous replacement and collisions,
normal project round-trip of real remapped topology, null/empty payload/
invalid distinctions, cleanup switches, replacement count, limits and
cancellation. Run:

```sh
cargo fmt --all -- --check
cargo test --locked --test path_null_contracts
cargo clippy --all-targets --locked -- -D warnings
```

No Rust/Cargo toolchain or direct GitHub clone available in the authoring
environment. Native execution, CI, and GH1 executable oracle not yet verified.
The test Item enum is test-only and is not a new runtime graph value.

**Not completed:** main still lacks native Value::Path / Value::Null and
their Bake/CLI/UI/graph adapters. #687 owns those additions but is not merged
and its proposed Path Compare/Replace Paths contracts differ from GH1.
Integrate these primitives when reconciling #687 with main; test actual
native Path/Null .morph round trips then. The project round-trip here covers
existing numeric values/empty branches after a real path remap only.
Explode Tree multi-output is out of scope. GH2 parity not claimed.

### Additional composition checks

Deconstruct Path converts validated path indices back to numeric values, exactly invertible within the existing nonnegative i32 index range. See [GH1 public component reference](https://grasshopperdocs.com/components/grasshoppersets/deconstructPath.html). Regression coverage composes Replace Paths with the existing Simplify, Graft, Path Mapper, Flatten, and ordinal branch matching, including an explicitly empty branch and independent expected results. This is an API contract, not a registered native Path node or an executable Grasshopper oracle.
