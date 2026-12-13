# PCB and robot mechanical contracts (#1348, #274)

## Scope and ownership

Base main: `29305e2b9b9015ac1143966cab004438eed03623`.
Audited the base tree, AGENTS.md, the registered `MechArm2r`,
`MechArm2rInverse`, `MechJacobian2r`, their existing regression tests,
and the existing B-rep extrude/box/translate/Boolean/STEP APIs. Code search
returned no hits even for the known MechArm2r identifier; it is not proof
of absence. The base tree and direct file reads establish the inspected
paths. The actual #1173 diff includes yaw+2R FK/IK, cubic joint trajectory,
and planar circle clearance in `src/scientific/extensions/robotics.rs`
(head `3a00cfe8e6dfce343039c8604deb21aecd02c0af`); do not duplicate its
NodeKind IDs, dispatch or trajectory generator. #1481 owns the new rigid
assembly API; its inspected diff is separate `src/assembly.rs` plus
`src/lib.rs`. Do not duplicate part storage, assembly solver, reference IDs,
collision kernel, project codec or GUI. Shared module declarations may
need a trivial merge reconciliation. No new dependencies.

## PCB JSON v1

See `tests/fixtures/pcb/board_v1.json` for a complete synthetic example.
This is a NODES-specific interchange dialect, not a KiCad schema. No
KiCad implementation or electrical-design code is copied. Board bottom
Z=0; +Z is top, XY right-handed, no implicit Y flip. Explicit units are
`mm` or `inch` (1 inch = exactly 25.4 mm). All coordinates, diameters,
thickness, component and connector bounding boxes and enclosure inputs
are converted together. All unknown fields or unknown versions/units are
errors. JSON serialization normalizes to mm, without changing .morph.

- Outline: one simple straight-edged closed XY ring (last point not repeated),
  including concave outlines; no curved outline or internal routing slots.
  Reuse the existing bounded polygon triangulation validator.
- Holes: circular, vertical, through the board; unique ID, center, diameter.
  Reject edge-touching/outside/overlapping holes. The B-rep bridge generates
  exact rational circle curves for profile holes.
- Components: supplied world-coordinate 3D bounding boxes including heights.
  Keepouts are supplied reserved-free bounding boxes. Component and connector
  envelope overlaps, keepout intrusion, cavity and post interference are
  reported conservatively, including unresolved box overlaps. Intentional
  component contacts with the board (e.g. through-hole pins) are not assessed.
- Enclosure: supplied rectangular inside cavity, wall thickness, required
  clearance and annular post wall thickness. Board bottom is Z=0, cavity
  floor top lies below Z=0. Open-top shell generated as independent floor,
  four walls (MinX, MaxX, MinY, MaxY), and posts in hole order.
  Posts have a bore of the mounting-hole diameter, not a thread or validated
  screw specification. Board, floor, wall and post are native BrepValue
  objects for the existing CAD bridge; not a new assembly model.
- Connectors: one explicit side and bounding box per connector. The box must
  cross the complete side wall. A rectangular cutter includes requested gap
  plus 1e-6 mm and overcuts both wall faces, while leaving nonzero edge webs.
  No top/bottom or corner opening; no strength, insulation, connector insertion,
  sealing, tolerance stack or manufacturability certification.
- The report returns Japanese issue strings and the side/cutter with ID.
  A nonempty issue list blocks build. Unsupported formats fail explicitly,
  no partially built result on a kernel failure. JSON report can be serialized.
  Limits: 256 KiB JSON; 256 outline vertices, 64 holes, 128 components,
  128 keepouts, 16 connectors; coordinate magnitude <= 1e5 mm; positive
  dimensions > 1e-6 mm. Existing kernel limits also apply.
- STEP is tested only through the existing geometry codec; JSON metadata is
  not represented in STEP. No direct KiCad/STEP PCB semantic importer,
  direct manipulation GUI, board-to-assembly persistence, or physical tests.

## Robot API

`limited_planar_ik` delegates to the existing planar analytic inverse node,
checks both elbow branches, rejects singularity |sin(q2)| <= 1e-8,
enumerates equivalent angles within the explicit joint limits and selects
the nearest to the unwrapped seed (ties deterministic). It re-evaluates
existing FK and checks residual <= 1e-9 times total link length. Angles
are degrees; distances mm. No implicit branch or turn change of a path.

`check_trajectory` is an offline, piecewise-linear joint-angle trajectory
checker with strictly increasing authored times in seconds. It places the
existing planar 2R skeleton into a yaw plane solely for 3D capsule-sphere
collision. Joint limits hold throughout each linear segment. Static sphere
obstacles and link capsule radii are explicit. The path is not a robot
controller or a planner; no arbitrary mesh, self-collision, swept CAD
assemblies, moving obstacles, dynamics, velocity/acceleration limits,
time-optimal path or 6-axis orientation IK.

For segment parameter s in [0,1], a conservative upper bound on speed of
any link point is

    L = (l1+l2)(|delta yaw|+|delta q1|) + l2 |delta q2|

with angle differences in radians. Distance to a static sphere is
1-Lipschitz with respect to link point movement. The clearance lower bound
is minimum sampled signed distance - L/(2*(n-1)) - numeric margin.
Clear requires a positive lower bound in every segment; contact means a
sampled nonpositive distance; otherwise Indeterminate. The numerical
margin is conservative but not a formal interval arithmetic certificate.
Witness includes original segment time, link and obstacle indexes.
Limits: links 0.01..1e5 mm, joint ranges within +/-3600 deg, 2..65 waypoints,
1..64 obstacles, 2..512 samples/segment and 4096 total samples.
Cancellation checked at each segment/sample and existing mechanism evaluation.

## Independent expectations and CI

`cargo test --locked --test electromechanical_1348_274` proposes five
integration tests (including subcases):
- Synthetic 60 x 40 x 1.6 mm board with two radius 1.5 mm circular holes:
  analytic volume 3817.3805328941535 mm³, each annular 5 mm post
  106.02875205865551 mm³, floor 7000 mm³; wall with rectangular 11 x 7.4 mm
  opening 1837.2 mm³ (small added numeric gap tolerance).
- Native STEP export/import board bounds, topology closure and volume.
  Inch conversion 25.4 mm, 3.175 mm bore, 1.5875 mm thickness;
  rejection for malformed outline, duplicate/outside holes, interference,
  connector not crossing full wall, unsupported JSON and cancellation.
- Known target [40,30] mm for links [40,30] mm: positive elbow [0,90] deg;
  alternate [73.73979529168804,-90] deg; wrapped [360,450] deg; unreachable,
  singular and joint-limit errors.
- 3D arc path yaw 0 to 90 deg, shoulder 0 and elbow 90 deg. A sphere
  at [sqrt(2),sqrt(2),0.5] mm intersects link 2 only at intermediate poses.
  With 2 samples, min sampled separation 1.35 mm, conservative lower
  approximately -1.007194499 mm: Indeterminate. With 3 samples, min
  -0.15 mm, witness at 1 second: Contact. Far sphere yields Clear.
  Multi-obstacle/multi-segment time, invalid input and cancellation.

Independent Python calculations verified the analytic volumes, alternate
elbow angle and two clearance outcomes on 2026-12-08. They do not execute
the Rust implementation. Local cargo/rustc/rustfmt are absent and direct
GitHub clone DNS failed. The repository Check workflow supplies Linux
fmt/check/strict Clippy/test and Windows test/build (Windows depends on
Linux). Tests, formatting, native B-rep/STEP and Windows runs are unverified
until the final-head workflow result. Do not mark either issue complete or
merge until exact-SHA CI and review confirm the remaining scope.

No real PCB, machine, robot, external CAD exchange or safety certification.
