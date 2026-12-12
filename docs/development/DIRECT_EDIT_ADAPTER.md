# Direct CAD edit adapters (#1065 / #263)

Original base: `b6adb9e7688104acc1971ac87c617ca8b9fc0699`.
Follow-up main audit: `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd`.

This is a partial independent increment. The new `nodes::direct_edit` module is
a value-level command adapter, not a second scene, node evaluator, command
registry, or history stack. No kernel algorithms, picking, viewport rendering,
project codecs, dependencies, or existing node identifiers are changed.

## Operation boundaries

| Route | Operation | Source effect |
| --- | --- | --- |
| Gumball (#941) | Graph-side transform branch/handle preview | Gumball owner decides explicitly; no automatic inverse solve |
| Independent direct editing | `prepare_direct` then `DirectPreview::accept` | Original immutable value is retained in replacement; no Graph argument or write |
| Inverse parameter update | `prepare_parameters`, `verify`, then `ParameterPreview::accept` | Only declared numeric bindings are changed after approval and matching stamp |

The command/scene owner must resolve independent object IDs (#1062), verify
locks and native topology picks (#1052/#1018), store session identity and a
monotonic revision (including selection changes, geometry changes, undo/redo,
open/close), run expensive preparation on its existing worker, discard stale
results, and apply an accepted replacement atomically with its existing
document checkpoint. Never pass a tessellated display edge index as a native
edge index. Never silently treat a generated preview as an independent scene
object. No operation here performs automatic Bake, relinking or parameter
inference. Boolean tool stays unchanged; Join explicitly replaces all input
sheets, other operations replace one object except explicit batch affine transforms;
Split returns every piece or an error. Move/Rotate/Scale/Mirror accept an
ordered selection of at most 64 independent values. A single error or
cancellation discards the entire prepared result; aggregate output weight
is checked while accumulating the batch. The scene owner maps new pieces/metadata to object IDs; do not invent
persistent topology identities in this adapter.

### Native coverage

- Move, arbitrary axis/pivot Rotate, positive per-axis Scale, arbitrary plane
  Mirror: reuse the existing affine value mapper and native SolidCraft
  transform_matrix. Curves retain exact runtime geometry; plane and
  nonperiodic rational tensor NURBS surfaces retain their parametric form,
  knots and weights. Mesh reflection corrects triangle winding. SubD whole
  Move uses existing cage edit, and explicitly indexed cage-control
  translations use the same API. Unsupported Cage rotation/scale/mirror,
  analytic/periodic surface transforms not representable by the existing
  exact-form API, and legacy Solid are refused rather than meshed.
- Native B-rep planar Trim, Split (all pieces), sheet Join (requires one shell
  and preserves face count), Boolean (explicit operation and readonly tool),
  selected-edge Fillet/Chamfer, indexed opening Shell, OffsetSolid delegate
  to existing adapters/kernel. B-rep transforms/splits preserve native
  closure of closed inputs. Exact curve trim/split use native parameter
  intervals. Empty edge selection is refused (never accidentally fillet all).
  Empty Shell openings is explicit sealed hollowing; positive thickness only
  on main. Errors and cancellation propagate; kernel calls may not cancel
  mid-call. Previews and geometry are immutable, shared via Arc. No automatic
  precision degradation to a mesh or error masking.
- NURBS control-point and evaluated-point edits are owned by open #1088;
  merge and connect those adapters instead of writing a parallel implementation.
  Exact arbitrary trims and joining curves, freeform analytic transforms,
  stable topology selection and direct scene commit/UI are not implemented
  here. Native kernel limitations (including fitted offsets/fillets where
  applicable) still apply. Closure checks do not certify global topology,
  tolerances or self-intersections.

### Parameter update

Handle owners specify target node, canonical input key and scalar value.
`resolve_parameter_binding` exposes the unique destination, current scalar,
allowed range and integer contract without modifying the graph. The same
resolver is used again during preparation, so a stale or newly shared
binding cannot bypass validation. Show its error when the handle cannot
be resolved; no automatic destination selection.
Supported static geometric kinds are whitelisted. A literal numeric input
may be changed, or one directly connected enabled, unbaked Number with only
one live/dormant consumer may be edited. Range and integer contracts are
enforced without clamping. Computed, ambiguous/shared, baked, disabled,
unsupported, duplicate and out-of-range destinations fail with a reason;
wires, node IDs and source graph stay unchanged during preparation.

The caller discloses `destinations()`, evaluates the candidate on the
normal trusted-project worker via `verify` (use an isolated evaluator or
existing preview workflow, never from the UI thread), displays the resulting
preview and downstream impact, then explicitly confirms. Verification refuses
incomplete, cancelled, empty target or any graph-error result. This
conservative policy also refuses unrelated existing graph errors. The
application must enforce its normal permissions for file/script nodes during
evaluation; this is not an external/untrusted graph execution API.
`accept` refuses unverified or stale candidates and compares both structural
graph equality and parameter bits, including signed zero; it does not change
the graph if there is no edit. Use the existing app EditTracker/History for
one checkpoint. Multi-handle changes may be staged as one transaction; no
general inverse solver, automatic discovery of arbitrary upstream expressions,
constraint solving, Gumball input or GUI bindings are introduced.

## Coordination

Open #941 (non-destructive Gumball), #1018 (display geometry selection),
#1083 (shape history), #1088 (NURBS control editing), #1106 (typed command
sessions) were audited. #1062 and #1063 own scene and command registration.
The seven supplied open PRs #1022–#1028 were inspected: independent surface
fillet, native repair, signed shell/openings, NURBS fitting, boundary
matching, curved trim quadrature, and chamfer. This PR relies only on main
APIs, not these unmerged branches. Re-test adapters after they land; in
particular #1024 expands shell thickness and #1028 changes chamfer pick
handling. No duplicate kernel algorithms.

## Verification

Separate test suites:
- `cargo test --locked --test direct_edit` (10 functions): affine coordinates,
  ordered batch transforms and atomic rejection, exact curve/surface,
  cage edit, native transforms/split/trim/join/Boolean/fillet/chamfer/shell,
  positive/negative/zero offset and invalid face, cancellation and stale preview.
- `cargo test --locked --test inverse_parameter_edit` (3 functions):
  explicit local and upstream parameter evaluation, read-only handle discovery,
  real graph History and v1 encode/decode roundtrip,
  ambiguous/shared/computed/unverified/stale/cancelled bindings.

The previous head `93a5d6eb44755a3154891933dfafb0a19c43d642` failed the formatting step in
[Check 47824741119](https://github.com/07egta/NODES/actions/runs/47824741119);
all 53 reported rustfmt hunks were applied against matching source context.
The updated head includes a batch transform change and separate test suites;
its formatting, compilation, strict Clippy and tests must be rechecked.
Expected dimensions and volumes are independent analytic test oracles, not
measurements. Direct scene Undo remains a replacement contract, not an
integrated scene history. Windows desktop operation is not verified; there is no
Windows GUI runtime or local Rust toolchain in this session. Do not close
#1065 or #263 until scene/command/viewport integration and actual operation
tests pass.
