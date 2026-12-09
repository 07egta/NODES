# STEP foreign analytic geometry exchange audit

Pinned starting main: `ce63f51c848f4d91eea199396165a292f2e11f2d`. Draft only; do not merge.
This is a test/qualification increment, not a new STEP codec or B-rep implementation.

## Scope and independent oracle

Two original AP214 millimetre fixtures generated using OCCT 7.9.3.1
(`cadquery-ocp==7.9.3.1.1`), then normalized to one Part 21 statement per
line (whitespace only). Geometry was constructed independently of NODES:

- `BRepPrimAPI_MakeSphere(gp_Pnt(-13,7,4),6,0.,pi/2)`: closed upper
  hemisphere with planar equator. Surface area = 3*pi*r^2 = 108*pi,
  volume = 2*pi*r^3/3 = 144*pi, centroid (-13,7,6.25).
- `BRepBuilderAPI_MakeFace(Geom_CylindricalSurface(gp_Ax3(gp_Pnt(-8,5,2),
  gp_Dir(0,0,1),gp_Dir(1,0,0)),4),0,pi/2,0,7,1e-8)`: open 90-degree
  cylinder patch. Surface area = 4*7*pi/2 = 14*pi. No solid volume.

| Fixture | OCCT solids / faces | Area (mm^2) | Volume (mm^3) | Bounds (mm) |
| --- | --- | --- | --- | --- |
| hemisphere | 1 / 2 | 339.2920065878062 | 452.38934211712734 | (-19,1,4) to (-7,13,10) |
| cylindrical_sheet | 0 / 1 | 43.98229715026 | N/A | (-8,5,2) to (-4,9,9) |

Actual local OCCT read, rewrite AP214, and re-read of each normalized
fixture succeeded; BRepCheck_Analyzer valid at both reads, measurements
above unchanged. Local file Git blob SHA matches the committed fixture:
`55e5bdcb783e2299f7df39a2d1f1ac6bfbcf0cf4` (hemisphere),
`5d54b1cd4f99f1c28efa2d5028d3b03a057aedfc` (sheet).
This is independent fixture evidence, **not** evidence that NODES has run.

Native test uses strict NODES import/export, two complete cycles, checks
original analytic area/volume and absolute bounds every cycle, native
closure and one shell, no mesh fallback or unmeshed faces, preview radius
samples, and no volume for an open sheet. Raw face counts may differ
between kernels due to splitting periodic surfaces; do not equate raw
counts with geometry preservation. Acceptance tolerances 0.02 mm and
0.2% for area/volume account for tessellation-based measurement, not an
ISO STEP universal tolerance. Native source execution is pending CI.

## Existing and unsupported scope

Main's [kernel STEP tests](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/crates/sc-kernel/src/step_in/tests.rs#L349-L391)
already exercise native box, cylinder, sphere, torus, Boolean-cut,
fillet and partial revolve round trips. The [17-part conformance corpus
test](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/crates/sc-kernel/src/step_in/tests.rs#L2273-L2319)
covers import-only conical/analytic/NURBS parts, placement, large/small
dimensions and washer. It explicitly leaves out torus_ring (meshing below
equator) and the large plate_900_holes. Do not count these as newly verified.

- #1422 owns mm/cm/m/inch box round-trip fixtures; #1743 owns foreign
  conical solid and sheet fixtures; #2007 owns signed axis/handedness.
  #293 is closed and its strict CAD exchange test is on this main.
- #578 owns bounded circle/ellipse trim corrections; #719 owns the
  STEP/IGES correction integration; #1813 owns reference traversal.
  Checked changed-file lists; none touches the new test paths. Targeted
  open PR searches for hemisphere, cylindrical sheet and spherical STEP
  found no matches; GitHub code search returned zero, so duplicate
  clearance is not exhaustive against parallel work.
- Source [geom.rs](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/crates/sc-kernel/src/step_in/geom.rs#L1-L7)
  explicitly leaves general free-form offsets and collapsed-radius
  offsets as import warnings. [step.rs](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/crates/sc-kernel/src/step.rs#L67-L131)
  rejects open sheets with unsupported intersection curves and
  unsupported export bodies. Standalone wireframe or unsupported items
  mixed with a solid must not be treated as complete exchange
  ([step_in/mod.rs](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/crates/sc-kernel/src/step_in/mod.rs#L487-L539)).
- Not qualified here: arbitrary trimmed/free-form NURBS, rational
  surface weights/knots, all STEP application protocols, assembly
  metadata, non-mm units, solid cavities, vertex-only sphere encodings,
  feature history, PMI, external CAD GUI behavior. Not qualified does
  not mean unsupported. No codec/B-rep changes, no new dependencies in
  product, no general STEP compatibility claim.

## Reproduction and CI

```sh
cargo test --locked --test step_foreign_analytic_contract -- --nocapture
NODES_STEP_ANALYTIC_OUTPUT_DIR=/tmp/step-nodes cargo test --locked --test step_foreign_analytic_contract
python scripts/verify_step_foreign_analytic.py tests/fixtures/step/foreign_analytic_audit /tmp/step-fixture-return
python scripts/verify_step_foreign_analytic.py /tmp/step-nodes /tmp/step-return --nodes-export
NODES_STEP_ANALYTIC_RETURN_DIR=/tmp/step-return cargo test --locked --test step_foreign_analytic_contract
```

Dedicated path-filtered Linux workflow checks out the exact PR head,
runs formatting and native fixtures, validates NODES export with OCCT
and feeds its AP214 re-export back into NODES. The ordinary Check
workflow remains unchanged. Rust/Cargo/rustfmt unavailable locally and
direct git clone failed DNS; no local Rust build or Windows run claimed.
CI results must be recorded against the final head, distinguishing
queued/skipped/failed from completed success. Retain Draft until the
native and cross-kernel exchange have actually been verified.
