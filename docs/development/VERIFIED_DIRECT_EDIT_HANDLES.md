# Verified direct-edit handles (stacked #1137)

Refs #1065 and #263, partial. #666 already has a separate implementation in #1173; do not add a second local deformation node.

## Integration contract

- Point drag: capture the selected Point node ID and the exact evaluated point, then apply the existing snapping / axis constraint to obtain a world-space millimetre target. Call `prepare_point_drag` at confirmation on the normal evaluation worker. Do not call it on every pointer event. The preview discloses exact parameter destinations and provides the checked point and staged graph. Only explicit approval with the same document/selection stamp may call accept. Use existing History/EditTracker to checkpoint exactly once; None is no-op. Other downstream shapes may recalculate; disclose that this is a generated-node edit, not independent CAD editing.
- No arbitrary inverse solving: only a single Point value on a single branch is supported. Changed coordinates use the existing scalar binding resolver (local parameters or a uniquely consumed Number). Shared or computed changed inputs, multiple output items, stale picks, nonfinite coordinates, cancelled evaluation and a mismatched result are refused. Unchanged coordinates are not edited. A signed-zero-only change is a numerical no-op.
- Profile extrusion: `prepare_profile_extrusion` uses the existing kernel's signed planar normal and exact supported NURBS profile. It returns a new native closed solid; the owner must retain the source profile with its original ID/attributes, add the new solid with a new ID and checkpoint once. Do not replace the profile. No sampled geometry fallback. No arbitrary direction, open or multi-profile/holes, face push/pull or SubD extrusion implemented by this adapter. Existing kernel tolerances and limits apply.
- This is a library adapter, not a connected Gumball GUI. The scene/selection and actual Windows pointer interaction remain integration gates. Never identify native entities using tessellation indices. Keep original geometry and selection untouched during previews.

## Independent acceptance checks

`cargo test --locked --test direct_edit_verified_handles`

Eight integration test functions: local + upstream point coordinates and exact expected graph, real history + project reload, stale/nonfinite/out-of-range, shared Number refusal + untouched-axis isolation, multiple-item refusal, no-op/cancel/stale stamp and graph mutation, signed rectangular extrusion (3 x 2 x 4 = 24 mm³, six native faces, signed preview Z extents), invalid/cancelled/stale extrusion, computed changed-axis and nonplanar/legacy sampled profile refusal. The assertions are expected results, not executed measurements.

## Existing draft ownership and unresolved integration

| PR | Existing scope | Remaining |
| --- | --- | --- |
| #941 | Gumball movement/rotation/scale and non-destructive graph branches | native object selection, actual handle integration, precise commit and Windows GUI |
| #1137 | direct geometry operations and explicit scalar inverse | this stacked extension; merge the parent first, retarget/rebase and rerun CI |
| #1088 | NURBS control points and edit points | native picker and commit/history integration |
| #1173 | Local deformation, constant/linear/smooth radial/directional falloff | actual graph/GUI/CI acceptance; not duplicated |
| #1134 | independent CAD objects and Bake | new-object insertion and metadata integration |

At audit, Check runs 47715834779, 47843348585, 47823656045 and 47844662053 failed at formatting, Windows skipped. This child applies the single logged formatting hunk from the pinned #1137 head only. The child also uses the evaluator's required Sync cancellation signature. Other owners' branches are untouched. Local Cargo/rustc/rustfmt unavailable, direct clone DNS failed; exact child-head CI must be inspected before any merge. The parent is behind main; this stack is intentionally based on its pinned head, not a claim of mergeability with latest main.
