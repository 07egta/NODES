# Direct creation integration candidate (#1064, #691)

This is an isolated integration candidate, not a replacement for the topic
PRs. Current audited main: `29305e2b9b9015ac1143966cab004438eed03623`.
Exact upstream ancestry retained:

- #1133 `5b4299eb22932dde0de4a59d30713fb66f1e5d05`: native creation.
- #1171 `9d6fd5822d7ab83362186811c138ecb47d24f68d`: work plane,
  projection, snapping and measurement.
- #1134 `99aa98472eab0354d94b3a14da100149f8d5b67a`: independent
  object insertion, metadata, persistence, history.
- #1106 owns command UI/tickets; #1177 and #1119 own Plane migration.
  #1319 owns independent Bake metadata fixtures.

Shared app/lib/viewport hunks were checked against the common ancestor
`db4e2d07ffa13e790e50d19e52a29ba082d2fdcd` and applied with unique exact
context to main. Other files were taken from their corresponding owner
heads. Exact-head Check runs 47843044717, 47846190667 and 47842729121 all
failed at rustfmt. Their 2 + 8 + 2 logged formatting corrections were
applied on this branch only, without changing the owner branches.

## New increment

`PrimitiveInput` resolves local, world, relative and previously picked
world points through the existing WorkPlane. Multi-point requests use the
previous resolved point as their relative reference. It uses the existing
plane axes and normal, then the native CreateRequest for preparation.
Point, line, polyline, rectangle, circle, arc (angle/three points), spline,
bounded plane, bilinear surface, box, sphere, cylinder, cone are mapped.
The already-picked world coordinate is not rotated or snapped again.

The native preview is consumed on confirmation with Project::cad_insert;
the caller must first check the original document/revision, active plane,
selection, target layer and command ticket. The adapter deliberately does
not create a second command runner, graph, renderer, layer or codec.
No approximation of unavailable freeform shapes is added.

## Authored checks

- cargo test --locked --test direct_creation_integration
- cargo test --locked --bin NODES direct_creation_numeric_and_screen_points_share_exact_geometry
- cargo test --locked --test direct_creation
- cargo test --locked --test cad_scene
- cargo fmt --all -- --check
- cargo check --workspace --all-targets --locked
- cargo clippy --workspace --all-targets --locked -- -D warnings
- cargo test --workspace --locked

The new fixture uses real viewport camera projection/inverse intersection
for orthographic and perspective coordinates (f32 screen, f64 geometry)
and native preview identity, scene insertion, history, normal-copy reload
and failure paths. It is not a raw mouse-event or real Windows desktop test.
No local Rust toolchain; direct git clone fails DNS. No tests claimed passed.

## Remaining acceptance gates

- Normal CAD command toolbar and actual mouse capture/gesture routing,
  preview display, revision/confirmation/cancellation and layer eligibility.
- Render/select independent scene objects with a distinct object identity;
  do not represent them with hidden graph nodes or conflicting NodeId values.
- Native Value::Plane/DataType::Plane and typed Bake/morph migration are
  still pending shared model/evaluator/serialization and #1177/#1119.
  A bounded PlaneSurface is not a Plane data value.
- Validate actual on-disk save/reopen, normal Windows GUI Undo/Redo, all
  primitive dimensions and freeform command integration. The fixture tests
  the normal-copy codec in memory, not a desktop file dialog.
- Integrate owner PRs first, then reconcile/retarget this candidate without
  duplicate changes; exact-head CI must pass. Never merge this draft or
  close the issues merely because a fixture was authored.
