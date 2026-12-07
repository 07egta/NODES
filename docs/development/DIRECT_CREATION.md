# Direct CAD creation adapters (#1064)

## Scope and integration

Original base main: `b6adb9e7688104acc1971ac87c617ca8b9fc0699`.
Updated against main `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd`.
The original Check workflow (47824398863) stopped at rustfmt; all 39
reported formatting hunks were applied with exact source-context matching.
The updated head still requires fresh CI; no build/test pass is claimed.

`nodes::direct_creation` is a **node-free geometry adapter**; no Graph/NodeId,
evaluator, scene, layer store, event routing, history, file schema or separate
command registry is introduced. Main's `src/viewport.rs::PreviewItem` is still
node-ID scoped, and `persistence::Project` holds a graph rather than an
independent CAD scene. Do not simulate direct CAD by appending hidden nodes.

- #1062 owns the independent scene, layer/object identity and save/reopen.
- #1063 / draft PR #1106 owns command steps, tickets, revision checks,
  GUI/CLI/MCP routing, preview scheduling and confirmation.
- #1066 / draft PR #1094 owns work-plane and local/relative coordinate input.
- Reuse existing snapping, constraints, selection and viewport, not replacements.

The adapters are independent of unmerged changes and deliberately do not
modify their files. Shared `src/lib.rs` module declarations need ordinary
merge reconciliation.

## Contract

1. Resolve all mouse hits, coordinate entry, units and work-plane vectors
   using the command/work-plane owner. All lengths and world coordinates
   supplied here are f64 millimetres; angles are degrees.
2. Resolve selected objects to immutable native Arc<Curve> snapshots and
   retain the source identity and revision in the command session. Validate
   target layer existence/editability in that same session.
3. Create a typed `CreateRequest`. Run `prepare(&stop)` on the existing
   asynchronous preview worker, never synchronously for heavy B-rep commands.
   Cancellation is cooperative at existing kernel boundaries; a single kernel
   operation may not be interruptible. Discard cancelled or superseded results.
4. Display `PreparedCreation::preview()`: Value::Point coordinates,
   Value::Curve points cache, or the existing SurfaceValue/BrepValue mesh.
   Preview geometry is NOT a replacement for native geometry.
5. On Enter/explicit acceptance, compare the original document, revision,
   source selection and target layer, then consume `into_value()` into the
   existing scene owner's atomic insert/history path. The same exact native
   Arc is returned; no second computation or approximation occurs. On Esc,
   drop the result. On revision mismatch, discard and regenerate.
6. Undo/Redo and save/reopen must act on the independent native object, not
   the preview mesh or a Graph bake. The adapter intentionally does not
   implement a second scene, history or codec.

Example (for a command handler, not a new command registry):

```rust
use nodes::direct_creation::{Axes, CreateRequest};
let request = CreateRequest::Box {
    corner: [12.0, 20.0, 30.0],
    axes: Axes::XY,
    width: 40.0,
    depth: 25.0,
    height: 10.0,
};
let prepared = request.prepare(&|| false)?;
// Display prepared.preview(), check revision and target, then consume
// prepared.into_value() in the caller's existing atomic insertion.
# Ok::<(), String>(())
```

## Geometry availability

| Operation | Existing API | Result / limitation |
|---|---|---|
| Point, Line, Polyline, Rectangle | Point value, NurbsCurve::polyline | world points / exact degree-one curve |
| Circle, Arc, ArcThreePoints | CurveGeometry::arc / through_three | exact rational conics; oriented frame or picked points |
| Spline, NurbsCurve | NurbsCurve::uniform / new | nonperiodic control-point splines; explicit weights/knots |
| Plane | PlaneSurface::new | oriented bounded mathematical plane |
| BilinearSurface, NurbsSurface | NurbsSurface::bilinear / new | exact control-net surface; V fastest, existing limits |
| Box | kernel_bridge::box_solid / native transform_matrix | exact B-rep, local min corner and orthonormal axes |
| Sphere, Cylinder | kernel_bridge::sphere / cylinder | native solid, arbitrary center/base/axis |
| Cone | kernel_bridge::revolve | rotate a closed triangular section; kernel may refuse |
| Patch | kernel_ops::planar_patch | native sheet from closed planar boundary only |
| Extrude | kernel_bridge::extrude | closed planar profile + optional coplanar holes; signed height relative to bridge's normal (+Z when possible) |
| Revolve | kernel_bridge::revolve | planar profile with coplanar axis; open closure only by explicit opt-in |
| Loft | kernel_bridge::loft(false) / loft_sheet, NurbsSurface::bilinear | ordered closed planar sections for ruled solid; planar sections for open sheet, or exact bilinear Value::Surface for two affine line sections (ordered, oriented endpoints); no silent smooth-to-ruled fallback |
| Sweep | kernel_bridge::sweep1 | closed planar profile, open degree-one rail whose start is on section plane; curved rails refused rather than silently sampled |

The adapter rejects non-finite coordinates/dimensions, invalid axes,
degenerate polyline edges, unsupported native profile types, higher-degree
rational profiles the bridge would approximate, open curves that the bridge
would silently reclassify as closed, and results without
the requested native closed topology for solid commands. Planar conversion
uses the existing tolerance; control-hull coplanarity is checked as well.
The world-coordinate limit is checked on inputs and generated control points
where applicable, and sampled output preview vertices; this is not a
certified analytic bound on arbitrary B-rep output. Mesh closure is not a
substitute for native shell closure. Native closure is not a proof of all
geometric/topological validity. Loft/sweep shape quality remains limited by
the underlying existing kernel. No new geometry algorithms are introduced.

## Verification

`tests/direct_creation.rs` contains fourteen regression functions: exact
curve lengths/endpoints, rotated plane and box bounds, rational curve and
NURBS surface evaluation, sphere/cylinder/cone/revolution/loft/sweep volumes,
patch area, extrusion with a hole, immutable selected profile, preview/final
Arc identity, cancellation, invalid inputs, refusal of unsupported freeform
sources, a node-free native STEP round trip, an exact two-line sheet loft with
ordered endpoints and area, and near-closed open rail refusal. Volume checks for curved
solids use finite tolerances around analytical values (not exact analytical
measurements of kernel output). The tests are authored but **not executed**
in this environment (cargo/rustc/rustfmt unavailable; git clone DNS fails).

Required before promotion:

```sh
cargo fmt --all -- --check
cargo check --workspace --all-targets --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --locked --test direct_creation
cargo test --workspace --locked
```

After #1062/#1063/#1066 integration, Windows desktop acceptance is still
required: choose CAD mode; pick or type coordinates with the same command
registry; validate orientation and dimensions on rotated construction
planes; change a number and preview, cancel with Esc (no object created);
confirm once (one object on selected layer, zero new nodes); edit a source
curve during a pending preview (old result refused); Undo/Redo; save/reopen
a mixed set of native curves, surfaces, and B-rep solids. Confirm actual
screen behavior and repeat commands. The STEP round trip is not a
substitute for .morph save/reopen or scene undo.

## Integration checkpoint (2026-12-07)

Reviewed independent scene PR #1134 at
`d1e23c0ea15686b8e72a647f74ea01b6fcab1ab7`.
Its public `Project::cad_insert(&Value, CadMetadata, cancel)` is the
appropriate commit path after explicit acceptance; no new scene or hidden
graph nodes should be added. The source command must retain document
revision, selected object revisions and layer validity until insertion.
Scene insertion currently encodes the value, so in-memory preview Arc
identity is not a claim of save/reopen equivalence. Verify actual decoded
native geometry (including the new mathematical sheet loft), layer and
stable object identity after save/reopen and one Undo/Redo transaction.
PR #1106 currently stages graph operations, not this independent object
path. PR #1094 resolves construction-plane coordinates. All three were
unmerged at this checkpoint. Actual picking, command wiring and native
scene rendering remain unimplemented in this PR.

This PR is a partial implementation and must not close #1064 or #1050.
