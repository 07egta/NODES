# DXF BLOCK / INSERT / OCS independent contract

Refs #261, #1067; coordination with #1109 (codec) and #1080 (drafting). Do not close either issue.

## Scope and current state (2026-12-08)

- Main audited: `29305e2b9b9015ac1143966cab004438eed03623`. No native DXF codec is present at this SHA.
- Existing draft #1109 head `4e0fe4f0aa8d6e871a24e4f800ad4eef3ec50b11` adds a group-preserving text DXF codec and CLI. Its Record::point returns stored coordinates, not WCS; editable CAD geometry conversion is not implemented. Its [Check run](https://github.com/07egta/NODES/actions/runs/47823414516) failed at formatting (DXF source and tests), so cargo check, Clippy, tests and Windows were skipped.
- No changes to that branch, DXF codec source, common Transform, CAD model, Hatch generation, dependency manifests or shared CI. The new oracle and dedicated CI are independent. The standalone harness compiles the pinned unmodified codec and CLI with pinned direct dependencies; its result is not a full NODES build, native geometry conversion, or a substitute for #1109's CI.

## Oracle

DXF stores INSERT insertion in OCS (10/20/30), scale (41/42/43, default 1), rotation in degrees (50, default 0), and extrusion (210/220/230, default +Z). BLOCK provides base b. Given normalized extrusion n, the arbitrary-axis algorithm constructs u = normalize(Wy × n) if both abs(nx) and abs(ny) are strictly less than 1/64, otherwise u = normalize(Wz × n); v = n × u. Let A = [u v n], i be the stored OCS insertion, R a right-handed rotation about local Z, S the signed scale matrix. WCS position of a block-coordinate point p is:

    A i + A R S (p - b)

Nested references compose this affine map from child to parent to WCS. The asymmetric three directed marker lines start at b=(1,2,3) and have local lengths 2,3,4. Their color IDs avoid unordered matching that could hide reflections. The script fixes analytic expected coordinates independently of ezdxf and NODES.

| Case | Expected WCS marker origin | Distinguishes |
|---|---|---|
| DEFAULT | (10,20,30) | nonzero base, omitted defaults |
| MIRROR | (10,-5,7) | 90 degrees, negative X, nonuniform XYZ |
| TILT | (-5,-0.6,9.2) | (0,0.6,0.8) extrusion, nonzero OCS elevation, nonuniform scale |
| NEG_Z | (-2,3,-4) | reverse normal |
| NEAR / EDGE / FAR | (0,0,0) | both branches and equality at the 1/64 boundary |
| ANGLE | (-3,4,2) | non-right-angle rotation in degrees |
| NESTED | (106,14,-4) | two levels, distinct nonzero bases, mixed scaling and rotations |

For example TILT maps the local X endpoint to (-5,-3.8,11.6), Y endpoint to (-3.5,-0.6,9.2), Z endpoint to (-5,6.6,18.8). LINE start/end are WCS even with an extrusion direction; CIRCLE/ARC and LWPOLYLINE are OCS (including elevation). Those entities are checked separately. Cases do not claim support for MINSERT arrays, singular or nonfinite normals, sheared nested INSERT representation, XREF, nonuniformly scaled curved block entities or native editing.

## Reproduction

Python 3.10+ and dev-only ezdxf:

    python -m pip install ezdxf==1.4.4
    python scripts/verify_dxf_ocs_contract.py --fixture-only --write-fixture fixture.dxf

The R2013 ASCII fixture is regenerated independently by ezdxf; geometry and oracle are fixed, metadata timestamps/GUIDs need not be byte-deterministic. Fixture-only mode must not be described as a NODES test. Local ezdxf 1.4.4: 66 point comparisons, max Euclidean error 2.51214793389404e-15 mm versus 1e-9 mm tolerance; 1,922 ordered groups; no audit errors/fixes.

For actual text transport, build nodes-dxf from #1109 or its integrated successor and run:

    python scripts/verify_dxf_ocs_contract.py --binary target/debug/nodes-dxf

On Windows use target/debug/nodes-dxf.exe. Both roundtrip and decode/encode routes must preserve the full ordered group stream (including numeric spelling); external reread must pass the same independent WCS checks. The executable must be real; local rustc/cargo and direct Git DNS were unavailable at audit time. Native geometry import/export is still unimplemented; these checks do not demonstrate rendering or editable CAD semantics. The dedicated workflow checks out this PR head and the pinned codec head separately, then tests the exact codec/CLI in a small isolated Cargo harness (no edits to their source). CI status is recorded separately on the PR.

## References

- [Autodesk DXF BLOCK](https://help.autodesk.com/cloudhelp/2024/ENU/AutoCAD-DXF/files/GUID-66D32572-005A-4E23-8B8B-8726E8C14302.htm)
- [Autodesk DXF INSERT](https://help.autodesk.com/cloudhelp/2024/ENU/AutoCAD-DXF/files/GUID-28FA4CFB-9D5E-4880-9F11-36C97578252F.htm)
- [Autodesk DXF OCS](https://help.autodesk.com/cloudhelp/2024/ENU/AutoCAD-DXF/files/GUID-D99F1509-E4E4-47A3-8691-92EA07DC88F5.htm)
- [Autodesk Arbitrary Axis Algorithm](https://help.autodesk.com/cloudhelp/2024/ENU/AutoCAD-DXF/files/GUID-E19E5B42-0CC7-4EBA-B29F-5E1D595149EE.htm)
- [Autodesk LINE](https://help.autodesk.com/cloudhelp/2023/ENU/AutoCAD-DXF/files/GUID-FCEF5726-53AE-4C43-B4EA-C84EB8686A66.htm)
- [ezdxf INSERT](https://ezdxf.readthedocs.io/en/stable/blocks/insert.html)
