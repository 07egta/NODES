# IGES trimmed rational NURBS independent qualification (#261)

## Scope and evidence

Audited main `29305e2b9b9015ac1143966cab004438eed03623` (2026-12-08 JST).
This is a fixture/test-only handoff. No production codec, shared NURBS or B-rep trim changes.
Do not close #261. Existing open IGES owners: #1097 fixed-record integrity/freeform solid
round trips; #840 spline export and explicit lost-sheet rejection; #515 support references;
#576 ellipse trim; #615 model-space linear paths; #580 arc reflection; #603 units;
#719 integration. None of their files/branches is modified. Existing main tests already
cover planar holes and reversed segments; this audit adds an asymmetric rational,
nonplanar sheet with non-unit UV knots and three independently authored alternatives.

## Source specification and analytic oracle

IGES 5.3 §§2.2.4, 4.24 (128), 4.32 (142), 4.34 (144):
https://www.paulbourke.net/dataformats/iges/IGES.pdf#page=195
External translator reference: https://www.occt3d.com/dev/doc/overview/html/occt_user_guides__iges.html .
Original fixtures, no third-party source copied. Type 110/102 line/composite curves,
Type 142 support and parametric/model pointers (PREF 1/2/3); Type 144 one outer,
one clockwise inner loop. Parameter entities use directory use flag 05.
All files are ASCII, 80-column records, millimetres, resolution 1e-6;
numbers are not split across P records.

The rational degree-(1,1) support has knots U=[2,2,6,6], V=[-3,-3,1,1],
weights [1,2,1,2] in IGES U-fastest order, control points (0,0,0),
(30,0,0), (0,20,0), (30,20,6). Let t=(u-2)/4 and s=(v+3)/4.
Then x=60t/(1+t), y=20s, z=xy/100. Nonplanar, orientation +z.
The active knot interval is [2,6]×[-3,1]. Outer model XY box [10,30]×[5,15];
hole [15,20]×[7.5,12.5]. Outer UV [2.8,6]×[-2,0]; hole UV
[10/3,4]×[-1.5,-0.5]. 10/3 is written as 3.333333333333333.

Expected one open face, two wires, eight straight model edges, projected area 175 mm²,
surface area = integral of sqrt(1+(x/100)^2+(y/100)^2) over outer minus hole,
179.82421147969185 mm² (32-point Gauss-Legendre quadrature in both directions).
Perimeter = sum of Euclidean lengths of the eight lifted line segments,
80.94682543104035 mm. Sample S(4,-1)=(20,10,2) mm. UV classifications:
(3,-1) inside; (3.6,-1) in the hole/outside; (2.5,-1) outside outer;
(3.6,-1.5) on the hole boundary. No volume is defined for the open sheet.

| Fixture | 142 representations | Git blob (identical bytes externally tested) |
| --- | --- | --- |
| dual.igs | BPTR+CPTR, PREF=3 | 6d0db988829dd667939047d6e67dd1388f8d92f1 |
| uv_only.igs | BPTR, CPTR=0, PREF=1 | dc199184ffecf2c100b56d86f1968ad944480fd7 |
| model_only.igs | BPTR=0, CPTR, PREF=2 | dc3b84b6dd427509a7b728904c86b87e37c4dc90 |

## Independent measurement, NOT NODES

Executed OCP 7.9.3.1 / OCCT IGESControl_Reader, TransferRoots, OneShape;
BRepCheck_Analyzer, TopExp_Explorer for face/wire/edge counts,
BRepGProp.SurfaceProperties (requested relative tolerance 1e-10) and
LinearProperties; BRepAdaptor_Surface.BSpline and BRepClass_FaceClassifier.
Re-exported each via IGESControl_Writer("MM",0), then re-read its output.

| Fixture | OCCT import area mm² | OCCT re-import area mm² | Import perimeter mm | Re-import perimeter mm |
| --- | ---: | ---: | ---: | ---: |
| dual | 179.82420529222838 | 179.82420528041598 | 80.94512831800228 | 80.94512831800228 |
| uv_only | 179.82420529222838 | 179.82420527793778 | 80.94512825108701 | 80.94512825108701 |
| model_only | 179.82420529222836 | 179.82420528041590 | 80.94682543104034 | 80.94682543104034 |

All six shapes valid, one face/two wires/eight edges, rational B-spline, support bounds
and weights retained, S(4,-1)=(20,10,2), four UV classifications correct.
Max absolute area error from oracle 6.202e-6 mm²; max perimeter discrepancy
0.001698 mm (OCCT measurement/reconstructed edges; not NODES error).
Model-only trim bounds differ from oracle by at most 2e-15 in printed values.
This validates the fixture and independent reference round trip, not NODES.

## Native source audit at pinned main

- [iges_in.rs:819–870](https://github.com/07egta/NODES/blob/29305e2b9b9015ac1143966cab004438eed03623/crates/sc-kernel/src/iges_in.rs#L819-L870):
  Type 128 degrees, expanded knots, poles and weights become a STEP B-spline; the explicit
  U/V range after poles is not emitted here. In this fixture range equals active knots;
  a separately restricted, higher-order range must not be claimed supported.
- [iges_in.rs:1595–1686](https://github.com/07egta/NODES/blob/29305e2b9b9015ac1143966cab004438eed03623/crates/sc-kernel/src/iges_in.rs#L1595-L1686):
  Type 144 creates outer+inner loops; Type 142 rejects CPTR<=0 and uses BPTR only to
  infer starting orientation. UV-only case is expected unsupported; full UV mapping,
  PREF handling and original pcurve preservation are not demonstrated. Type 141
  processes model curves/sense, skipping associated pcurve pointers.
- [iges_in.rs:1425–1470](https://github.com/07egta/NODES/blob/29305e2b9b9015ac1143966cab004438eed03623/crates/sc-kernel/src/iges_in.rs#L1425-L1470):
  open surfaces produce an open-body warning. Strict application admission may reject that warning.
- [iges_out.rs:573–630](https://github.com/07egta/NODES/blob/29305e2b9b9015ac1143966cab004438eed03623/crates/sc-kernel/src/iges_out.rs#L573-L630):
  exporter selects MANIFOLD_SOLID_BREP/BREP_WITH_VOIDS only, so open-sheet export is
  expected to fail ("nothing to export"); #840 additionally rejects mixed sheet loss.
- [iges_out.rs:520–550](https://github.com/07egta/NODES/blob/29305e2b9b9015ac1143966cab004438eed03623/crates/sc-kernel/src/iges_out.rs#L520-L550):
  Type 508 loop coedges are written with zero associated parameter curves. Even for
  closed solids, original pcurve round trip is not shown.

## Native test commands and interpretation

```sh
cargo test --locked --test iges_trimmed_surface_audit -- --nocapture
cargo test --locked --test iges_trimmed_surface_audit -- --ignored --nocapture
```

First command: structural/analytic oracle, two strict import geometry checks, and a
diagnostic UV-only check. Explicit "UNSUPPORTED" is NOT an import success.
Second command: three independent strict two-cycle geometry tests. Ignored by the normal
suite because an unsupported feature must not be disguised as passing or break unrelated
integration; run explicitly to qualify. The geometry checks require one open face and eight
distinct matching line segments, sampled endpoint/edge error <=0.005 mm, area error
<=0.2 mm² and total boundary length error <=0.02 mm. Tolerances are proposed diagnostic
thresholds, not contractual NURBS accuracy. Reject nonfinite values, missing or
duplicate boundaries. The sample-based boundary test is not a certified Hausdorff bound.

For full qualification after importer/exporter work, also compare raw Type 128 degrees,
knots, weights and active/declared range, both UV curves, loop sense and association
against source. With an intentional reparameterization, record the explicit UV map and
verify corresponding physical points and the four in/out/on classifications. Record
representation loss separately from geometric equivalence. The Rust tests check the rational
support on reimport but do not yet assert exact UV mapping or analytic derivatives.
Add Type 143/141 and a closed manifold with curved Type 126 boundaries as separate
follow-ups; existing #1097 already covers a hollow freeform closed solid.

## Status / handoff

Local Rust compiler, cargo and rustfmt unavailable; direct GitHub git DNS unavailable.
No NODES binary or Rust test execution occurred locally. Native geometry errors:
**not measured**, not zero. Source-based expected blockers: UV-only CPTR, open sheet export,
UV data discarded/reconstructed. Rust formatting, compile, Clippy, Linux/Windows Check
and exact-head native results require hosted CI. Main exact push runs/statuses returned
no records at audit time. Do not infer CI success from a different SHA.
No new dependency; external OCCT is optional and never bundled into NODES.
