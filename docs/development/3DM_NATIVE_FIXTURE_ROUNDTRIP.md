# Independent native 3DM fixture round trip

Base: ce63f51c848f4d91eea199396165a292f2e11f2d. Refs #261 (partial).
No production, codec, attribute, Cargo manifest, lockfile or shared workflow edits.
Existing #1427 covers synthetic attribute/unit fixtures, #1564 synthetic free/mixed geometry,
#1101 mesh admission and losses, #918 curved B-rep, #848 multiple B-reps,
#957 planarity, #928/#879 trimming. This audit instead reuses the four **unchanged
native archives already on main**, including three Rhino-authored files and the
McNeel openNURBS V7 mesh example. No new binary redistribution.

## Method

The manifest in the Python script pins each source Git blob, expected original
archive version, geometry type, topology and (for the B-reps) analytic bounds.
The source and NODES-written output are separately opened with McNeel's
openNURBS-based rhino3dm 8.17.0. No NODES codec is used for the oracle.
Check IsValid, single-object type, topology, physical bounds at 0.0001 mm
absolute tolerance, mesh vertex position multiset and output archive 70/mm.
The official pyramid starts as four triangles and one quad and must return six
triangles, not the original quad. The Rhino boxes are 10×20×30 mm (analytic
volume 6000 mm³, area 2200 mm²); the open sheet is 20×15 mm (analytic area
300 mm²). The independent oracle checks bounds and topology, not mass properties;
the existing Rust import tests already exercise the analytic area/volume.

Object name, raw object color, color source, layer name/color, material source
and index, and mesh normal/color/UV channel counts are recorded on both files.
Equal defaults or equal counts do not establish value/semantic preservation.
Material index alone does not prove material identity; resolved materials and
non-default synthetic attributes belong to #1427. Report only observed changes.
The public mesh and B-rep APIs carry geometry, not Rhino object attributes.
Mesh import triangulates quads; B-rep import reconstructs planar topology from
accepted plane carriers; exact original UV parameterization/IDs are not guaranteed.
Curved B-reps, blocks, multiple bodies on export and standalone curves/surfaces
are outside this test's positive subset. Do not treat this as full 3DM fidelity,
Rhino GUI validation, or certification of all archives. In particular matching
bounds and topology do not prove all trims, winding or surface parameters.

## Reproduce

Use a clean checkout, Rust toolchain 1.100.0 and Python 3.12 with
rhino3dm==8.17.0 installed in an isolated environment.

    cargo build --locked --example rhino_native_fixture_roundtrip
    python scripts/audit_3dm_native_fixtures.py --self-test
    python scripts/audit_3dm_native_fixtures.py --sha "$(git rev-parse HEAD)" --probe target/debug/examples/rhino_native_fixture_roundtrip --output /tmp/native-3dm-audit

Use the .exe path on Windows and an unused output directory outside the repository.
The dedicated workflow checks out exact PR head and publishes JSON/output files
with SHA and probe/fixture hashes; it does not merge. Main's normal Check remains
unchanged. A failing source check is an invalid/inapplicable fixture, not a
confirmed NODES defect. Missing or failed runs are not evidence of success.

References:
- https://github.com/mcneel/rhino3dm
- https://mcneel.github.io/rhino3dm/python/api/Brep.html
- https://mcneel.github.io/rhino3dm/python/api/Mesh.html
- https://developer.rhino3d.com/api/rhino3dm/type/rhino.fileio.file3dm/
- tests/import_3dm_brep_tests.rs and tests/import_tests.rs (provenance and expected values).
