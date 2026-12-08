# CAD parameter reference assignment

Stacked on #1222 (#1134 independent CAD scene). The starting main was
`b6e148016e1a7a6c5827b76f21647addb8bc2685`. Main does not yet contain
`Project.cad_scene`; the parent branch is intentionally not duplicated.

- Existing ParamPoint, ParamCurve and ParamMesh use exact type matching.
  The existing Reroute supports Surface, B-rep and polygon Cage without
  adding a Surface node or changing the node registry.
- Single-selection inspector lists document-local object IDs, names and
  existing snapshot type hints. Incompatible choices are disabled.
  Clicking a compatible choice confirms it; dismissal or Cancel changes
  nothing. No pending ID is kept in the app.
- Fully decoded world-space shape and target are checked on commit.
  An existing wired or manually fixed parameter is never overwritten.
  Valid references may be replaced in place, with the existing snapshot,
  cycle, capacity, cancellation and document validation guards.
- Refresh uses the same exact type check; detach keeps the last snapshot.
  Deleting a referenced object is refused under the parent contract.
- No changes to Bake codec, stored schema, topology identity, geometry
  types, evaluator, viewport, or file format. Scene-backed viewport
  picking and a dedicated Surface parameter remain separate work.
- Tests: existing geometry parameters and generic surface reference,
  downstream wires and save/reload; cancellation, mismatch, missing
  target/object, existing inputs/fixed values, refresh/rebind/detach.
  The inspector test replays pointer selection and cancellation using
  egui RawInput. No physical Windows desktop claim.
