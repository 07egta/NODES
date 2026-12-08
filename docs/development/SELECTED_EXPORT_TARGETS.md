# Selected export targets: graph-backed partial delivery

Base: b6e148016e1a7a6c5827b76f21647addb8bc2685

## Scope and dependency
This draft exposes explicit selected GRAPH NODE export through existing mesh
(STL/OBJ/PLY/3MF) and 3DM facilities. Independent CAD scene objects cannot be
exported as selected objects from this main: the independent object system is
unmerged draft #1134, and the normal CAD workspace is unmerged draft #1128.
Do not describe this as full CAD selected-object export or merge it as complete.

## Implemented safety
- Existing full Output export actions remain unchanged.
- Mesh output uses the existing Selected source mode, whose source key rejects a
  changed selection or revision during file selection. Empty selection fails.
- Selected 3DM captures node IDs on invocation and rechecks them when accepting
  the destination. It rejects stale evaluation or changed graph/selection and
  never falls back to all Output nodes. Cancellation and project changes clear
  the capture.
- Explicitly chosen hidden-from-preview graph node results remain eligible
  regardless of current preview mode. This is not CAD layer visibility.
- Geometry codecs, graph selection implementation, export format choice UI and
  project format are unchanged.

## Tests and remaining work
selected_export_target_fixtures test single, multiple, empty, preview-source
independence and selection invalidation. Exact-head CI and native Windows UI
still need verification. Integrate #1134/#1128 first, then replace graph IDs
with independent CAD object IDs, apply real hidden/layer visibility policy,
and test CAD single/multiple/empty/hidden cases and roundtrip files.
No unverified claim about CAD-object selection is made. Remain Draft.
