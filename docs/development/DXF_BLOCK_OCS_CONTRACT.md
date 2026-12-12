# DXF BLOCK / INSERT / OCS coordinate contract

Refs #261, #1067 (partial, do not close). The independent fixture is based on main
`29305e2b9b9015ac1143966cab004438eed03623`. The owner of the actual DXF codec
is [draft #1109](https://github.com/07egta/NODES/pull/1109), audited at
`4e0fe4f0aa8d6e871a24e4f800ad4eef3ec50b11`. Main has no DXF codec at
the audited SHA. #1109 transports ordered group values, not evaluated CAD
geometry: its Record::point returns stored coordinates explicitly.
Its exact-head Check run 47823414516 reported failure; no success is inferred.
This PR adds only an independent developer verification tool and evidence;
no Hatch, shared Transform, CAD model, codec, runtime dependency or saved format
change. The coordinate-aware import/export implementation belongs to #1109 or
a separately coordinated follow-up.

## Public specification and analytic oracle

- [Autodesk BLOCK](https://help.autodesk.com/cloudhelp/2024/ENU/AutoCAD-DXF/files/GUID-66D32572-005A-4E23-8B8B-8726E8C14302.htm):
  block name and base point (10/20/30).
- [Autodesk INSERT](https://help.autodesk.com/cloudhelp/2024/ENU/AutoCAD-DXF/files/GUID-28FA4CFB-9D5E-4880-9F11-36C97578252F.htm):
  insertion coordinates in OCS, scaling (41/42/43), degree rotation (50),
  extrusion (210/220/230), defaults of unit scale, zero rotation, +Z normal.
- [Autodesk arbitrary axis algorithm](https://help.autodesk.com/cloudhelp/2024/ENU/AutoCAD-DXF/files/GUID-E19E5B42-0CC7-4EBA-B29F-5E1D595149EE.htm):
  normalize N; choose Y_world cross N if both |Nx| and |Ny| < 1/64,
  otherwise Z_world cross N. Normalize X; Y = N cross X.
- [Autodesk OCS](https://help.autodesk.com/cloudhelp/2025/ENU/AutoCAD-DXF/files/GUID-D99F1509-E4E4-47A3-8691-92EA07DC88F5.htm),
  [LINE](https://help.autodesk.com/cloudhelp/2025/ENU/AutoCAD-DXF/files/GUID-FCEF5726-53AE-4C43-B4EA-C84EB8686A66.htm)
  and [CIRCLE](https://help.autodesk.com/cloudhelp/2020/ENU/AutoCAD-DXF/files/GUID-8663262B-222C-414D-B133-4A8506A27C18.htm):
  LINE endpoints remain WCS even with extrusion, but circle centers are OCS.
- [ezdxf INSERT reference](https://ezdxf.readthedocs.io/en/stable/blocks/insert.html):
  independent external reader, matrix44 and virtual_entities.

For a block-local point p and base b, column-vector convention:

    w = A(N) * (i + Rz(theta) * diag(sx,sy,sz) * (p-b))

A(N) is the OCS basis in its parent frame, i the OCS insertion point.
Nested transforms compose inside-out. For entities inside a block that use
OCS, convert entity coordinates to the block frame before the INSERT transform.
Do not apply entity extrusion to LINE endpoints. Do not apply units twice;
this fixture explicitly declares millimeters (INSUNITS=4).

The PART fixture uses base (1,2,3), start (2,4,6), end (-1,3,4);
the six top-level references use insertion (10,20,30). Expected coordinates
are independent, hand-derived from the specification (not ezdxf output).

| Case | Expected WCS start | Expected WCS end |
| --- | --- | --- |
| Default | (11,22,33) | (8,21,31) |
| +90 degrees, scales (2,3,4) | (4,22,42) | (7,16,34) |
| -90 degrees, scales (-2,3,-4) | (16,22,18) | (13,16,26) |
| +90 degrees, negative Z normal | (-4,22,-42) | (-7,16,-34) |
| +90 degrees, N=(0,.6,.8) | (-4,7.6,46.8) | (-7,7.6,36.8) |
| Negative X scale | (9,22,33) | (12,21,31) |
| Nested assembly with nonzero base | (32,32,56) | (20,29,48) |

Additional checks: raw insert positions and attributes, both block bases,
standalone WCS LINE with tilted extrusion, OCS CIRCLE with tilted extrusion,
and circles at Nx=1/128 and exactly 1/64 (strict threshold).
Expected maximum Euclidean coordinate error <= 1e-10 mm for this small fixture.
This is a fixture-specific tolerance, not a universal CAD accuracy claim.

## Reproduction and evidence

Optional Python developer utility only, using the same ezdxf approach as #1109;
a Rust application/runtime dependency is unnecessary and would duplicate the
codec. Install the tested external reader in a developer environment:

    python -m pip install ezdxf==1.4.4
    python tools/verify_dxf_block_ocs.py --fixture-only

Local execution with ezdxf 1.4.4:
- Generated R2013 source DXF: 34 vector checks passed, maximum error
  1.7763568394e-15 mm, no audit errors or fixes.
- Independent LF canonical text reference: 34 vector checks passed,
  same maximum error and all 1841 ordered group pairs identical.
- Python syntax check passed. This is **not NODES execution**.

When the codec is available in the checkout, run:

    cargo build --locked --bin nodes-dxf
    python tools/verify_dxf_block_ocs.py --binary target/debug/nodes-dxf

On Windows, use target/debug/nodes-dxf.exe. The script separately exercises
roundtrip and decode/encode, verifies all original groups, and rereads
both outputs with ezdxf against the analytic expectations. A missing executable,
nonzero exit, lost group, audit error/fix or coordinate discrepancy fails.
No NODES codec run was possible locally: cargo/rustc unavailable and GitHub
direct Git DNS failed. Main does not yet include the CLI. The dedicated
fixture is not proof of native geometry import, export or UI rendering.

## Handoff

Integrate or fix #1109 first; use the binary mode against its exact head and
record the output before claiming coordinate-preserving DXF transport. For
native CAD mapping, add an adapter to compare NODES-evaluated world-space
geometry directly to the same expected endpoints and circle centers. Reject
invalid/zero normals, missing/recursive blocks and unsupported semantics
rather than silently guessing; group-preserving transport alone is allowed
to retain those groups without interpreting them. MINSERT arrays, xrefs,
general nested shear, curve/ellipse conversion, arbitrary magnitudes,
negative-normal winding and CAD UI interoperability are outside the tested
subset. No claim of full DXF support or successful Rust CI.
