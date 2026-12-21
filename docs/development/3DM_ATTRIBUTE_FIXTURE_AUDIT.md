# 3DM object attribute acceptance audit (independent fixtures)

Refs #261 (partial, no auto-close). Audited main `29305e2b9b9015ac1143966cab004438eed03623`.
No codec, Bake, persistent ID, common attribute model, dependency or workflow changes.

## Existing ownership

- #1101: mesh admission/loss reporting and source matrix. Its changed files are
  docs/development/3DM_ROUNDTRIP_ADMISSION.md, src/export_3dm.rs and
  tests/rhino_mesh_admission_roundtrip.rs. This audit only adds a new example,
  Python developer script and this document.
- #848 multiple planar B-reps; #918 curved import; #957 spline planarity;
  #928 planar trim workflow. #1134 independent CAD/Bake attributes.
- #853/#854/#883 are existing 3DM codec work. Do not stack on open PRs.

## Independent fixture and oracle

Use McNeel's openNURBS-based **rhino3dm 8.17.0** Python package (developer-only)
to create archive-70 files and inspect NODES-produced files. 16 single-object
cases = standalone closed triangle box or planar B-rep box × mm/cm/m/inch ×
explicit object color or layer-derived color. Physical bounds in mm:
min (-25.4, 0, 12.7), max (25.4, 76.2, 114.3). Layer and object names contain
Japanese; RGB, layer membership, color source/effective RGB, assigned simple
material name/diffuse RGB/transparency and material source are explicit.
Expected data are defined independently of the NODES codec in the script.
The generator reads each fixture back and checks every expected field before
running NODES. A mismatch is invalid_fixture, not a NODES failure.
The probe uses public production parse_3dm / parse_3dm_brep_scene and write_scene
without copying metadata into the result. Matching is by unique object count,
not by mutable names or persistent IDs. A non-unique count makes attributes
unverifiable rather than arbitrarily assigning them. Document unit equality
and physical bounding-box equality (absolute tolerance 0.0001 mm) are independent.

## Reproduction (Windows PowerShell; Linux equivalent)

```powershell
py -m pip install rhino3dm==8.17.0
py scripts/audit_3dm_attributes.py self-test
py scripts/audit_3dm_attributes.py generate --out "$env:TEMP/nodes-3dm-attr-input"
py scripts/audit_3dm_attributes.py run --out "$env:TEMP/nodes-3dm-attr-run"
```

Use a clean checkout and new output directories outside it. The run mode
executes cargo run --locked --example rhino_attribute_roundtrip for every
validated reference file. report.json records source SHA, oracle version,
input/output SHA256, log hashes, exact expected/observed fields and status.
Exit 1 means at least one fixture/round-trip/attribute/unit mismatch; it is
**not** an expected-success test that masks missing metadata. Inspect
invalid_fixture, roundtrip_failed, and differences separately.
The existing Check workflow builds/tests all targets; it does not install
rhino3dm or execute this Python audit. No shared CI changes.

## Source audit (not measured)

| Contract | Current source evidence | Predicted result (not measured) |
|---|---|---|
| Object name | src/import/rhino.rs parse_3dm returns only Mesh; src/export_3dm.rs append_meshes creates geometry tessellation; src/export_3dm/brep.rs sets body/face name None | missing/changed |
| Layer membership/name/RGB | neither mesh nor B-rep public return/write signatures carry the original object layer table | missing/changed |
| Color source and RGB | mesh input only coordinates/triangles; B-rep export sets face/body color None | missing/changed |
| Assigned material | no original material table or binding passed through public geometry write APIs | missing/changed |
| Original document unit | exporter documents archive 70 in millimetres; importer documents mm coordinates | non-mm setting expected changed |
| Physical dimensions | codec supplies millimetre positions; no independent measurement yet | unknown; verify with bounds |

Source paths are pinned to the audited SHA. These findings concern the NODES
public geometry paths, not all capabilities of the vendored codec, and not
the future CAD object model. Scope excludes PBR textures, parent-layer
inheritance, layer-material assignment, object UUID retention, multiple
objects, other archive versions and full geometry equivalence beyond bounds.

## Evidence / limitations at submission

- Base Check exact head SHA 29305e2b9b9015ac1143966cab004438eed03623:
  https://github.com/07egta/NODES/actions/runs/47990341736 (completed, success).
- Local environment: no Rust toolchain, no rhino3dm, no GitHub DNS access.
  Actual reference generation, external readback, NODES round trips and
  field-loss counts: **not run**. The fixture is generated from explicit
  source, not a checked-in binary or a claimed Rhino desktop recording.
- Candidate SHA CI to be recorded on PR after submission; base success
  does not imply candidate success.
- Oracle/API sources:
  https://github.com/mcneel/rhino3dm
  https://mcneel.github.io/rhino3dm/python/api/Layer.html
  https://mcneel.github.io/rhino3dm/python/api/Material.html
  https://mcneel.github.io/rhino3dm/python/api/Brep.html
  https://mcneel.github.io/rhino3dm/python/api/GeometryBase.html
  https://developer.rhino3d.com/api/rhinoscript/object_methods/objectcolorsource.htm
