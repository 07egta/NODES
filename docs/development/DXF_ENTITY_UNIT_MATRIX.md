# DXF entity / layer / unit matrix — independent acceptance fixture

## Ownership and baseline

Main at `b6e148016e1a7a6c5827b76f21647addb8bc2685`: recursive tree has
no DXF module/CLI; `src/import.rs::Format` lists STL, OBJ, 3MF and 3DM.
`src/lib.rs` does not register a DXF module. Native DXF entity import/export
cannot be tested against main and must not be reported as supported.

Draft #1109 (pinned head `4e0fe4f0aa8d6e871a24e4f800ad4eef3ec50b11`)
provides ordered text group transport only. Its Check run
[47823414516](https://github.com/07egta/NODES/actions/runs/47823414516)
failed. Existing #1109 tests cover a basic mixed entity fixture and
one mm drawing, explicit unitless/absent header in minimal streams.
#1428 and #1433 own BLOCK/INSERT/OCS transforms, including tilted extrusion.
No production file, common CAD layer system, NURBS, or existing verifier
is modified here. This fixture complements (does not supersede) those PRs.

## New boundary cases

Five independently generated R2013 text drawings with identical raw geometry:
missing $INSUNITS, explicit 0, 1 (inch), 4 (mm), 6 (m).
No guessed physical scale; missing metadata is inspected in raw group pairs,
not via ezdxf's defaulted header. Compare every group and its value spelling.

| Entity / attribute | Independent expected result |
| --- | --- |
| LINE | Both endpoints and three distinct XYZ values; BYLAYER color and Unicode layer |
| CIRCLE | Center (-2,5,9), radius 2.5 |
| ARC | Center (10,-2,3), radius 4, CCW 270 to 0 degrees, endpoints (10,-6,3) and (14,-2,3) |
| LWPOLYLINE | Open/closed same vertices, variable start/end widths, elevation 7, last bulge -1 |
| Closing edge | Open has two lines only; closed has two lines plus clockwise semicircle; virtual reversed CCW arc center (2,0,7), radius 2, midpoint (2,-2,7) |
| Legacy POLYLINE | 3D closed flag bits 8 and 1, ordered XYZ values with distinct Z |
| LAYER | CUT_加工: color -5, frozen/locked/off, DASHED, plot 0; REFERENCE color 2; preserve entity references |
| Units | All five input variants retain raw values and unit declaration (or absence), without rescaling |

The positive Z normal is used throughout; nondefault extrusion, nested
blocks, arbitrary-axis transforms, hatch and spline contracts are excluded
to avoid existing coverage. Numeric points use absolute Euclidean tolerance
1e-10 in raw drawing units (not mm). Entity ordering and widths are exact.
The DXF files are generated at test time by pinned ezdxf; no external CAD
drawing is copied. Header timestamps/handles may vary between runs.

## Status / unsupported features

| Capability | Main | #1109 |
| --- | --- | --- |
| LINE/CIRCLE/ARC/LWPOLYLINE/POLYLINE/VERTEX/SEQEND | No native DXF route | Raw groups only; not editable geometry |
| LAYER and $INSUNITS | No native DXF route | Raw metadata; no CAD layer mapping, unit conversion or rendering guarantee |
| SPLINE, ELLIPSE, HATCH, DIMENSION, TEXT/MTEXT, BLOCK/INSERT, ATTRIB, proxy/unknown | No native DXF route | Raw groups may survive; semantic mapping and external references not implemented or certified |
| Binary DXF, DWG, legacy non-ASCII code pages | No DXF route | Explicitly rejected |

No production conversion or unsupported feature is added. A successful CLI
transport test does not demonstrate editable NODES CAD conversion, layer
visibility enforcement, or native export from NODES geometry.

## Reproduction

```sh
python -m pip install ezdxf==1.4.4
python scripts/verify_dxf_entity_units.py --fixture-only
# Only on a build that includes #1109, or the dedicated isolated CI harness:
python scripts/verify_dxf_entity_units.py --binary /path/to/nodes-dxf
```

The CLI path runs all three commands (roundtrip, decode, encode), compares
the complete ordered group list with source and checks both resulting
drawings with independent ezdxf. Windows uses nodes-dxf.exe.
Dedicated workflow checks out the exact fixture head and the pinned #1109
codec source. It builds the unmodified codec/CLI in a small isolated Cargo
workspace, pinning the direct serde versions from the baseline Cargo.lock.
This is not full application CI; transitive harness dependencies are not
locked and any build failure must be reported. No runtime dependency change.

Local result: ezdxf 1.4.4, 5 input cases, 30 modelspace entities, 32,973
input groups; independent canonical references matched exactly, no audit
errors/fixes, all analytic assertions passed. Python syntax check passed.
Script blob `35ce755787161aea9100eb704de43c27ae640738` matches the locally
executed file. Local Cargo/rustc unavailable; direct Git DNS failed.
NODES CLI, full Rust tests, Windows GUI, actual AutoCAD/Rhino read/write,
and native geometry conversion remain unverified locally.
Keep this draft; do not auto-merge or close #261/#1067.

## Public DXF references

- [LWPOLYLINE](https://help.autodesk.com/cloudhelp/2024/ENU/AutoCAD-DXF/files/GUID-748FC305-F3F2-4F74-825A-61F04D757A50.htm)
- [POLYLINE](https://help.autodesk.com/cloudhelp/2023/ENU/AutoCAD-DXF/files/GUID-ABF6B778-BE20-4B49-9B58-A94E64CEFFF3.htm)
- [LAYER](https://help.autodesk.com/cloudhelp/2026/JPN/AutoCAD-DXF/files/GUID-D94802B0-8BE8-4AC9-8054-17197688AFDB.htm)
- [HEADER / INSUNITS](https://help.autodesk.com/cloudhelp/2026/JPN/AutoCAD-DXF/files/GUID-A85E8E67-27CD-4C59-BE61-4DC9FADBE74A.htm)
