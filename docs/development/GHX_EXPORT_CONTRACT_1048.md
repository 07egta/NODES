# GHX export contract fixture (#1048)

Scope: independent **fixture-first** delivery, not a native exporter or a GHX
importer change. Audited main: 1daf5712ac431d53aad5bdc8fa8db1e64cde10f5.
Main src/ghx.rs implements inspect/convert (import only); nodes-cli exposes
inspect-ghx and convert-ghx, not export-ghx. PR #857 and #1123 touch src/ghx.rs,
#1123 owns explicit archive-to-wire bindings, #1117 owns ordered native fan-in.
Do not modify those contracts or .morph in this PR. Do not close #1048.

## Evidence and limits

- [McNeel GH/GHX file format](https://www.rhino3d.com/kb/labs-grasshopper-fileformat/):
  GHX is a typed hierarchical XML archive; the published description is not
  an exhaustive XML schema.
- [Component parameter server output list](https://developer.rhino3d.com/api/grasshopper/html/P_Grasshopper_Kernel_GH_ComponentParamServer_Output.htm)
  and [Write](https://developer.rhino3d.com/api/grasshopper/html/M_Grasshopper_Kernel_GH_ComponentParamServer_Write.htm):
  preserve ordered ports; type identifiers must not be confused with instance IDs.
- [IGH_Param AddSource](https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.igh-param/):
  append/insert have distinct order semantics.
- [GH_DocumentObject](https://developer.rhino3d.com/api/grasshopper/html/Properties_T_Grasshopper_Kernel_GH_DocumentObject.htm):
  component type GUID and instance GUID have different purposes.
- [Public McNeel regression archive](https://github.com/mcneel/rhinocodetests/blob/e86738465bf376b8230729d14448ab09f5aebecb/files-ui/test_gh_scriptmenu/test_plugin_script_with_menu_rc8.13.ghx)
  (reference only; no redistribution license identified): real legacy
  param_output indices 0/1 on Equality and a downstream Source referring to an
  output instance (not the component instance). No scripts were executed.
- [Speckle sample archive](https://github.com/specklesystems/GrasshopperAsyncComponent/blob/867e6d724f0ad519d3190f04e7a08206dcc92e45/SampleGhFile.ghx),
  Apache-2.0; included byte-for-byte with upstream license. Blob
  1f66ade8c8bfdb258006eaf0abb4b012509ce46e. It demonstrates legacy
  param_input/param_output and a standalone slider instance reference.
  This fixture contains a third-party component and is not a native NODES
  mapping or a real XYZ/Dispatch export.
- multi-output.golden.ghx is an original synthetic contract, NOT a file saved
  by Grasshopper. Its fake component/type/instance GUIDs must never become
  registry mappings. It fixes an explicit identity-preserving archive case:
  X/Y/Z indices, Y then X into input 0, Y into input 1, unused Z, typed sparse
  persistent data paths {0;2}, {4;9} (empty), {10}, DataMapping, opaque data.
  This does not establish that GH writes empty branches or the chosen modifier
  in every version; those cases require authorized real multi-output captures.

## Independent verifier

Run from the repository root:

    python3 scripts/verify_ghx_export_contract.py --self-test --require-external
    python3 scripts/verify_ghx_export_contract.py tests/fixtures/ghx-export/multi-output.golden.ghx /path/to/export.ghx

The checker compares the *reviewed fixed archive* to a proposed writer result.
It ignores formatting whitespace between elements and physical ordering of
named/indexed dictionary entries, but not indexed identity, typed value order,
GUIDs, counts, unknown data, or significant leaf text. It is deliberately
stricter than general semantic GHX equivalence. Fresh native exports with newly
assigned instance GUIDs need a separately reviewed explicit ID mapping and
golden archive. No product importer is used as the oracle. No evaluation or
plugin loading. Python is a development-only fixture tool, not a CAD runtime
dependency. The synthetic self-test was run locally (positive dictionary order
case and eight detected mutations); the upstream fixture requires the CI check
or a local checkout containing the vendored bytes.

## Export implementation handoff

The future writer must map PortRef to the registered GH output's ordered index
and distinct instance GUID, map the target input key to its parameter
instance, preserve each target's Source order and all unconnected output
declarations, and keep parameter type IDs separate from instance IDs. Preserve
persistent paths, item order, types and modifiers exactly where representable;
volatile/evaluated native Data Trees must not be substituted for persistent
Grasshopper input data. Unsupported nodes, dynamic ports, metadata, and values
must result in a specific refusal or a documented lossless archive-preservation
path, not silent omission. Validate the full output before writing; keep any
existing destination on refusal. Do not guess component GUIDs or lower fan-in
to an unrelated component. Legacy param_input/output and modern ParameterData
must use separately verified layouts.

Remaining: production export API, real permitted XYZ/Dispatch + ordered fan-in
and sparse-tree captures, stable mapping integration with #1117/#1123,
destination-atomicity tests, actual Grasshopper open/re-save and value
comparison. A golden comparator passing is not an exporter passing. The
existing full Rust quality workflow and fixture check need exact-head
verification; no local Rust toolchain or direct git network is available.
