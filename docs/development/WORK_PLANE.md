# Construction planes / CPlane (partial #1066)

Based on main `b6adb9e7688104acc1971ac87c617ca8b9fc0699`. Existing `solidcraft_geom::Plane` and
`surface_kernel::Surface::evaluate` are reused; no new dependency, camera,
grid renderer, snapping, Gumball, Transform, graph evaluation or serialization
change. Related #263, #1050, #1064, #1066 and PR #933/#941 are not closed by
this increment.

## Operation

In the 3D preview's detail settings, open 作業平面. Select XY, XZ or YZ
(the existing sketch conventions: XZ's local Y is -world Z), or define an
origin and two world directions / three absolute world points. Selected
single evaluated point outputs can fill the point fields. For one selected
mathematical Surface output, enter normalized UV and use 曲面に合わせる.
The tangent frame uses U as +X and U × V as +Z. Singular UV fails. This is
a snapshot, not a live dependency on a source shape. For a single selected
exact B-rep, a zero-based current face index can select an exact oriented
planar face via Body::planar_face. Mesh bodies and curved/non-planar faces
are not accepted by this path; it does not use display triangles or
retain the transient face index as a durable reference.

Register/recall/remove named snapshots (128 names, 128 bytes per name).
The active plane and names are editing-session state, reset on document
replacement. Duplicate names do not silently overwrite; no persistence
migration.

Cartesian input uses millimetres and f64:
- `2,3,4`: absolute local; omitted Z = 0.
- `w2,3,4`: absolute world.
- `r2,3,4` or `@2,3,4`: relative displacement in active plane axes.
- `rw2,3,4` or `w@2,3,4`: relative world displacement.
- Set the world anchor from a selected point or resolved coordinates, or
  create a point (successful creation updates the anchor). Plane changes
  do not change the anchor; it is a coordinate snapshot, not undoable
  geometry. Explicitly clear it when needed.

Both world and local resolved values are displayed. Copy the world
coordinate or create a normal unconnected Point node with existing x/y/z
parameters. Creation is deferred to the existing end-of-frame edit
boundary; modal, replacement, competing graph edit, focus loss and native
close reject it. The normal graph history/evaluation handles the edit.
Preview point creation is limited to ±1e14 mm; conversion rejects
non-finite/overflowing results. Binary64 cannot recover differences smaller
than the representable spacing of very large world coordinates.

## Verification / remaining work

Unit tests use independently expected axes, coordinates and a sphere tangent,
large translated frames, tiny/huge direction magnitudes, invalid inputs and
named snapshots. UI-boundary tests exercise the actual Point evaluator,
invalid graph edits and ambiguous outputs. These tests have been authored,
not executed in a Rust environment. Required: fmt, check, strict clippy,
workspace tests at the final SHA and Windows native UI testing.

Not a complete Rhino CPlane replacement: no interactive B-rep face picking or
curved trimmed B-rep tangent evaluation,
on-screen CPlane grid/orientation, persistent named planes, multi-viewport
state, polar coordinates, direct CAD-object creation, snap/constraint or
Gumball integration. Those require existing or future separate subsystem
APIs. No Rhino superiority or measured precision/performance claim.
