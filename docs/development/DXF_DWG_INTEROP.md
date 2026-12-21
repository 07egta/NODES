# Text DXF / DWG interoperability (initial codec)

Refs #261 and #1067. Main audited at b6adb9e7688104acc1971ac87c617ca8b9fc0699.
No dedicated DXF/DWG codec or branch found. PR #1080 is drafting hatch/line-style
work, not a parser; this PR does not change it. NODES is MIT OR Apache-2.0.

## Scope and fidelity

The Rust `nodes::dxf` API and optional `nodes-dxf` binary retain the complete
ordered text DXF group stream. No mesh conversion, redraw, implicit scaling or
dropping unrecognized entities. This is a transport/document API, not yet
native NODES editable model import/export. The public record view exposes
section, kind, group indices, repeated fields and single stored points.
Editing JSON/group values requires the caller to maintain DXF references,
counts and entity-specific geometry. Validation checks stream framing and
known primitive value types; it does not certify CAD semantics or topology.

| Record | Transport read/write | Native editable CAD conversion |
| --- | --- | --- |
| LINE, ARC, CIRCLE | Stored points/radius/angles, extrusion and other groups retained | Not implemented |
| LWPOLYLINE, POLYLINE, VERTEX, SEQEND | Bulges, flags, widths, elevation, repeated vertices retained | Not implemented |
| SPLINE | Degree, flags, knot vector, weights, control and fit points retained | Not implemented |
| DIMENSION, TEXT, MTEXT | Style/geometry references, overrides, text segments/escapes retained | Not implemented |
| HATCH | Ordered boundary paths, flags, pattern and association data retained | Not implemented |
| BLOCK, ENDBLK, INSERT, ATTRIB | Definitions, nested references, scale and rotation retained without expansion | Not implemented |
| LAYER, other tables, OBJECTS, XDATA | Original groups and handles retained, including unknown records | Not interpreted |
| HEADER | $INSUNITS and $ACADVER accessible; absent units differ from explicit 0 | No coordinate rescaling |

ASCII or R2007+ UTF-8 text DXF only. Canonical output uses LF and unpadded
group codes; original numeric/text values (including whitespace) and order are
preserved, not byte-identical file formatting. Binary DXF, DWG and legacy
non-ASCII code pages are explicitly rejected. For old non-ASCII drawings,
re-export as R2007+ UTF-8 text DXF. No guarantee for every DXF variant;
proxy/external references remain opaque and are not resolved or executed.

Bounds: 64 MiB DXF, 1 million groups, 1 MiB per value, 128 MiB CLI JSON.
The API supports cancellation callbacks; the CLI uses normal process
interruption. Existing output files cannot be overwritten. A write failure
may leave a partial new file. JSON is a DXF interchange representation,
not a new .morph schema.

## CLI

```text
cargo build --bin nodes-dxf
nodes-dxf decode input.dxf new.json
nodes-dxf encode new.json output.dxf
nodes-dxf roundtrip input.dxf copy.dxf
```

Use a new output path. The Windows build is nodes-dxf.exe; the binary is not
yet wired into the GUI, shipping installer, file picker or drawing tools.

## DWG licensing / alternative

No DWG code, SDK, binaries or automatic external subprocess added.
- GNU LibreDWG: GPLv3-or-later; do not link/vendor it into the permissive
  NODES distribution without a separate licensing review. User-installed
  standalone dwg2dxf/dxf2dwg can provide an optional manual conversion
  route, subject to its own license and feature coverage.
- ODA Drawings SDK: membership and distribution contract required;
  no redistribution assumed. Autodesk RealDWG is likewise a licensed SDK;
  no rights have been established here.
- Alternative: use an authorized external CAD/converter to save as
  R2007+ text DXF, transport/edit groups, then convert back to DWG if needed.
  External conversion may alter unsupported objects; retain the DWG original
  and compare drawing units, entities, references, annotations and geometry.
  No native DWG compatibility claimed.

References (public specifications, no third-party source copied):
- Autodesk DXF entity reference:
  https://help.autodesk.com/cloudhelp/2024/ENU/AutoCAD-DXF/files/GUID-7D07C886-FD1D-4A0C-A7AB-B4D21F18E484.htm
- Group value types:
  https://help.autodesk.com/cloudhelp/2024/ENU/AutoCAD-DXF/files/GUID-2553CF98-44F6-4828-82DD-FE3BC7448113.htm
- Unicode:
  https://help.autodesk.com/cloudhelp/2019/JPN/AutoCAD-DXF/files/GUID-2553CF98-44F6-4828-82DD-FE3BC7448113.htm
- Header units:
  https://help.autodesk.com/cloudhelp/2026/ENU/AutoCAD-DXF/files/GUID-A85E8E67-27CD-4C59-BE61-4DC9FADBE74A.htm
- GNU LibreDWG manual:
  https://www.gnu.org/software/libredwg/manual/LibreDWG.html
- ODA membership/redistribution:
  https://www.opendesign.com/oda-membership

## Reproduction and validation status

```text
cargo fmt --all -- --check
cargo check --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --test dxf_interop
cargo build --locked --bin nodes-dxf
python tools/verify_dxf_interop.py --binary target/debug/nodes-dxf
```

On Windows use target/debug/nodes-dxf.exe. Optional development-only
ezdxf (tested version 1.4.4) is not linked into NODES. The verifier independently
generates an R2013 DXF and checks native entity counts/types, line precision,
arc angles, bulge, weighted spline knots, Unicode/MTEXT, dimension measurement,
hole hatch, nested blocks, layer and units, plus exact group order/values.
It tests both CLI roundtrip and JSON decode/encode and refuses overwrite.

Executed locally: `python tools/verify_dxf_interop.py --fixture-only`:
ezdxf 1.4.4 source and independent canonical reference valid, 6,902 groups,
zero audit errors/fixes. **NODES was NOT run.** Rust/cargo/rustfmt and direct
Git DNS are unavailable in the authoring environment. Rust tests, exact-head
CI, Windows and AutoCAD/Rhino/LibreCAD GUI interoperability remain unverified.
Do not merge as a complete DXF/DWG implementation until checks pass.
