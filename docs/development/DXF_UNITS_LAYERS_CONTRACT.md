# Planar DXF units, layers and polyline preservation contract

Refs #261, #1067 (partial; do not close). Baseline main `b6e148016e1a7a6c5827b76f21647addb8bc2685`.
No DXF document codec or native DXF mapping on this baseline. The open draft
#1109 (head `4e0fe4f0aa8d6e871a24e4f800ad4eef3ec50b11`) is an independent
raw-group transport; do not duplicate or silently implement its CAD mapping.
#1428 and #1433 address BLOCK/INSERT and arbitrary-axis/OCS transforms.
This fixture deliberately uses planar default extrusion, no BLOCK/INSERT,
no layer system edits, NURBS, hatch, or production changes.

## Independent expectations

R2013 text drawings generated on demand by ezdxf 1.4.4; five unit cases:
mm=4, inch=1 (25.4 mm), m=6 (1000 mm), explicit unitless=0,
and absent INSUNITS. Known units describe identical physical dimensions;
unknown units are checked as raw values, **not** assigned mm. LUNITS=2 is
a display convention. The codec must not scale coordinates, widths, or
dimensionless bulges automatically.

- LINE (-3,4,0) -> (0,0,0), length 5; CIRCLE center (3,-2,0), radius 6.
- ARC radius 8, angles 30 to 210 degrees, endpoints (4 sqrt(3),4,0) and
  (-4 sqrt(3),-4,0), respectively. All coordinates in mm for known units.
- Two LWPOLYLINE entities, one open and one closed, and a closed classic
  POLYLINE/VERTEX/SEQEND. Vertices (0,0), (4,0), (4,4); widths (1,2),
  (2,3), (3,4); bulges +1, 0, -1. Closed entities have 3 segments,
  open 2 (last bulge does not produce a closing segment). Analytic
  semicircle centers (2,0) and (2,2), radii 2 and sqrt(8), midpoints
  (2,-2) and (4,0). Widths scale with units, bulges do not.
- Layer CutCase: spelling, ACI -3 (off), flags 5 (frozen and locked);
  Guide ACI 5; entity references, default layer 0, BYLAYER and explicit
  ACI override remain distinct. No native CAD layer state inferred.
- ELLIPSE (center 8,9; major vector 4,0; ratio 0.5) is a preservation
  control only, not a promise of native geometry support.

Comparison tolerance: absolute 1e-10 and relative 1e-12; known-unit values
are normalized by the verifier only. Exact ordered code/value pairs are
compared after transport, including headers, table entries and subrecords.

## Support boundary

| Entity / feature | #1109 candidate | Native CAD import/export on main |
| --- | --- | --- |
| LINE, CIRCLE, ARC | raw group transport | absent |
| LWPOLYLINE, POLYLINE, VERTEX, SEQEND | raw group transport | absent |
| LAYER, INSUNITS, LUNITS | raw group transport; no scaling | absent |
| ELLIPSE, SPLINE, DIMENSION, TEXT, MTEXT, HATCH, INSERT, 3DFACE, proxy/unknown records | opaque/raw groups, not necessarily semantically validated | absent |
| Binary DXF, DWG, non-ASCII legacy code pages | explicitly rejected | absent |

This test is not a native conversion test and does not imply unsupported
entities are converted or rendered. No GUI, real CAD application, or
new unsupported-entity warning system is asserted.

## Run

```text
python -m pip install ezdxf==1.4.4
python scripts/verify_dxf_units_layers.py --fixture-only
python scripts/verify_dxf_units_layers.py --binary PATH_TO_NODES_DXF
```

The second invocation runs the actual CLI roundtrip and decode/encode
on all five independent fixtures. A dedicated Linux/Windows workflow
checks the exact fixture head and the pinned unmodified #1109 codec head,
and builds a minimal isolated Cargo harness as in #1433. It is not
a full NODES build. The workflow never merges or changes other branches.

Local verification: ezdxf 1.4.4, five cases pass; generated source and
canonical reference each audit clean; group counts 1700, 1700, 1700,
1700, 1698. NODES was NOT run locally: cargo/rustc absent, direct Git
DNS unavailable. #1109 exact-head Check run 47823414516 failed; the
new workflow and full PR Check status must be recorded separately.

References:
- https://help.autodesk.com/cloudhelp/2024/ENU/AutoCAD-DXF/files/GUID-A85E8E67-27CD-4C59-BE61-4DC9FADBE74A.htm
- https://help.autodesk.com/cloudhelp/2024/ENU/AutoCAD-DXF/files/GUID-748FC305-F3F2-4F74-825A-61F04D757A50.htm
- https://help.autodesk.com/cloudhelp/2023/ENU/AutoCAD-DXF/files/GUID-ABF6B778-BE20-4B49-9B58-A94E64CEFFF3.htm
- https://ezdxf.readthedocs.io/en/stable/dxfentities/lwpolyline.html
