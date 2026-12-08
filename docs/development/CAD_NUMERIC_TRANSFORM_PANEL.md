# Numeric direct-transform panel — integration handoff

Base main observed: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.
Prerequisite: Draft #1137 at `0caa7d1e3c7871b680a73eaaf6f4053b95d1d710` (7 ahead, 52 behind the observed main).
Main does not yet contain the independent CAD scene, normal CAD workspace or native
Move/Rotate/Scale command host. This is a stacked, reusable panel component, not an
integrated ordinary-CAD desktop feature. Do not merge until prerequisites are integrated.

## Contract

- Begin with the existing ordered selection of 1–64 independent CAD values and its
  document/session revision stamp. No geometry, graph or history changes while editing.
- Move: relative XYZ in canonical mm. Rotate: world pivot in mm, axis direction,
  signed degrees (-360…360). Scale: world pivot, uniform or independent positive
  XYZ factors (1e-6…1e6). Defaults: zero move/pivot/angle, +Z axis, unit scale.
- Strict finite numeric input, including negative decimals and scientific notation;
  blank, malformed, overflow, invalid axis and invalid factor disable confirmation.
  Explicit world coordinates only; no implicit CPlane conversion or absolute placement.
- One explicit confirmation returns a typed request, not a committed edit. Cancel or
  stale selection/document invalidates the panel without a request. The existing adapter
  performs geometry validation and prepares an all-or-nothing replacement.
- Host must run request preparation on the existing operation worker with cancellation,
  use a fresh stamp for every selection order/document/edit/layer/lock change,
  and recheck live stamp, stable IDs, locks, reference policy and geometry before
  accepting and committing all replacements in one existing history transaction.
  On host rejection, report the existing error and let the user reopen the panel.
  Do not treat matching selection counts as proof of stable identity.
- No new scene, Gumball, CPlane, transform math, search, CLI or persistence changes.
  This component deliberately has no toolbar launcher on a host that does not exist
  on its parent; #1128, #1134, #1106/#1169 and #1471 remain integration prerequisites.

## Regression fixtures

Run `cargo test --locked --lib direct_edit_panel::tests` and normal
`cargo fmt --all -- --check`, check, Clippy and workspace tests.

Six Rust test functions exercise existing adapter calls for ordered multi-point
move/rotation/axis-scale, uniform defaults and inactive fields, invalid input/retry,
cancel/stale/unsupported batch/cooperative stop, and actual headless egui pointer
press/release for disabled confirm, valid confirm, and cancel. These tests are authored
but not locally executed. Point results are independent analytic expectations.
The fixture does not prove desktop wiring, native scene history, or Windows rendering.

### Windows host acceptance after prerequisite integration (not run)

| ID | Action | Expected |
|---|---|---|
| T01 | Select two distinct independent shapes, move (-2.5,30,0.25) | Same delta; stable IDs and attributes; one Undo |
| T02 | Rotate (2,1,0) and (1,3,0) about (1,1,0), +Z, 90° | (1,2,0) and (-1,1,0) |
| T03 | Scale the T02 result about (1,1,0) by (2,0.5,3) | (1,1.5,0) and (-3,1,0) |
| T04 | Switch uniform/XYZ, enter 0.5; then invalid 0 or NaN | Valid scale; invalid cannot confirm |
| T05 | Edit fields then cancel; reopen | Geometry/history unchanged; fresh defaults |
| T06 | Change selection to other IDs of same count, lock a layer or switch document before confirmation | Reject stale request; no partial edit |
| T07 | Cancel the worker or mix supported and unsupported objects | No commit, no hidden source nodes |
| T08 | Confirm, Undo, Redo; attempt repeated confirmation | One atomic transaction, exact restoration, no duplicate |
| T09 | Narrow Windows window, Japanese labels, keyboard text editing | All fields and buttons accessible; record actual screenshot |

Report actual head and checkout SHA, OS/DPI, case ID, observed geometry and
history results. Mark missing prerequisites BLOCKED, not PASS. Official CI must
be inspected for the exact candidate SHA separately from the parent's CI.
