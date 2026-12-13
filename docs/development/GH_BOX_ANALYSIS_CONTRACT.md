# Staged Grasshopper Box analysis contract

Refs #1046; native integration depends on #1042/#1043 and native typed values.
Inspected main: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`.

Public component descriptions (not a recording from GH itself):

- https://grasshopperdocs.com/components/grasshoppersurface/deconstructBox.html
- https://grasshopperdocs.com/components/grasshoppersurface/boxCorners.html
- https://grasshopperdocs.com/components/grasshoppersurface/boxProperties.html
- https://grasshopperdocs.com/components/grasshoppersurface/evaluateBox.html
- https://developer.rhino3d.com/api/rhinocommon/rhino.geometry.box/isvalid
- https://developer.rhino3d.com/api/rhinocommon/type/rhino.geometry.boundingbox/

| Component | Ordered outputs |
| --- | --- |
| Deconstruct Box | P: Plane, X/Y/Z: Domain |
| Box Corners | A through H: Point |
| Box Properties | C: Point, D: Vector, A/V: Number, d: Integer |
| Evaluate Box | Pl: Plane, Pt: Point, I: Boolean |

`src/gh_box_analysis.rs` is a typed node-local implementation only, with one
tree per port. It reuses SolidCraft Plane, Vec2 and Vec3 for coordinate
transforms, and NODES Data Tree path validation. It takes an authored
plane and three intervals, not a mesh or inferred world AABB. Corner order is
local XY perimeter at minimum Z, then the corresponding maximum Z perimeter.
Negative local coordinates and flipped right-handed frames preserve their
meaning; decreasing intervals are rejected following RhinoCommon Box validity.
Singleton intervals are accepted as a staged policy, with repeated corners
retained. No generation, bounds, geometry kernel, global graph, evaluator,
codec, catalog or editor changes. The existing Box generator still returns Mesh.

The isolated contract uses one calculation per input item, then projects the
grouped results into distinct typed trees; all paths, item order and explicit
empty branches are preserved. Invalid paths, excess items and invalid/nonfinite
geometry return errors; a failed group publishes no partial tree. Evaluate Box
takes already-matched UVW tuples and extrapolates rather than clamps.
It reports inclusion from the resulting local position. This contract does not
attempt GH's general input matching. Degeneracy is an exact-zero dimension count
(0-3); collapsed area uses the rectangular surface-area formula. GH's precise
tolerance, collapsed-area and out-of-range/degenerate UVW behavior are not
confirmed by a live GH oracle. These policies must be checked before claiming
full compatibility. Plane validity uses an explicit 1e-9 orthonormality
tolerance; signed negative intervals are distinct from decreasing ones.

## Integration handoff

Current main has no native Box/Plane/Domain in Value or DataType; PortProject
lowers only XYZ/Dispatch secondary ports. PRs #1117, #1130 and #1119 are still
open at audit. Do not register these descriptors as native graph endpoints
or assign durable IDs until the shared typed model/evaluator owners agree.
The temporary BoxTree alias and AxisDomain should be adapted to the common
types rather than creating another persistent format. GH fixture comparisons
and ordinary downstream wiring remain outstanding.

## Verification

`cargo test --locked --test gh_box_analysis_contract` runs independent
expected-value fixtures. Existing Check CI runs workspace-root all-targets
formatting, check, strict Clippy and test on PR checkout. Local Rust and
direct Git access unavailable; no passing test/CI claim until observed.
