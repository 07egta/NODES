# File interoperability audit — #1048 / #261

Baseline main: `b6adb9e7688104acc1971ac87c617ca8b9fc0699` (2026-12-07). This is a source audit,
not a compatibility certification. No geometry kernel or dependency changes.

## Native endpoint bridge

`ghx::endpoint_migration::inspect_endpoints` retains the original bounded
inspection and exact source XML, plus source/target instance GUIDs, indexed
ports, ordered source slots and evidence distinguishing archived outputs from
unverified implicit outputs. `bind_reviewed_wires` wires an explicitly prepared
native PortProject using caller-reviewed GUID-to-PortRef/input-key bindings.
It never resolves by display name or falls back to primary. A missing binding,
missing/implicit unverified output, aliased output, occupied input, incompatible
type or native cycle fails without changing the supplied project. The archive
is returned alongside the candidate; it is not embedded in the native format.
It is a wire-only adapter, not a general converter or a new graph model.

Current PortProject enforces one wire per input. Ordered fan-in stays in the
inspection, and the native adapter refuses it until #1042 lands. Existing
two-slider Addition scalar conversion remains unchanged. Automatic XYZ and
Dispatch component GUID mappings and semantic translation, including modifiers,
defaults, clusters, sparse Data Trees and unknown components, are not claimed.
The fixture uses synthetic component GUIDs; binding to native point coordinate
projections and Dispatch A/B is explicit. The prepared native graph has
independent expected numbers and a sparse tree including an empty branch.

## Matrix (audited entrypoints)

| Format | Read | Write | Preserved / limits |
|---|---|---|---|
| GHX | bounded inspection; strict scalar conversion | no confirmed GHX writer | exact source in report, GUIDs and ordered sources; partial scalar execution only; no automatic multi-output/fan-in, plugin, tree or cluster migration |
| GH | no confirmed binary reader | no confirmed writer | binary archive research only; McNeel documents GH as binary and GHX as XML |
| 3DM | mesh and restricted native B-rep | mesh and one planar B-rep | geometry subset in mm; nonplanar and multiple B-reps refused/skipped, no full material/block/attribute roundtrip |
| STEP | B-rep / assembly subset | B-rep subset | units, placements, colour have existing tests; full AP242 and all product metadata not certified |
| IGES | existing B-rep importer | existing B-rep exporter | subset of units/colour and solids; general trimmed NURBS/assembly fidelity not certified |
| STL | ASCII/binary mesh | ASCII/binary mesh | triangles only; no standard embedded units, binary float32; weld tolerance |
| OBJ | geometry, polygon triangulation | geometry | no materials/texture/UV or original polygon reconstruction; weld tolerance |
| 3MF | limited flat Core mesh | Core mesh | units and instance transforms; no full component/extension/material roundtrip |
| PLY | no route in mesh import dispatcher | binary mesh, optional body colour | f64 writer; no native roundtrip claim |
| glTF | no confirmed route | no confirmed route | not in audited general mesh dispatcher/export enum; scene/material support unverified |
| GLB | no confirmed route | no confirmed route | same as glTF |
| DXF | no confirmed route | no confirmed route | no verified 2D CAD codec in audited entrypoints |
| SVG | no confirmed route | no confirmed route | no verified vector exchange codec in audited entrypoints |

Evidence: src/import.rs (Format, read_file), src/stl_export.rs (OutputFormat),
src/export_3dm.rs (encode_scene), src/ghx.rs (inspect, convert),
tests/cad_exchange_regressions.rs (STEP/IGES repeated exchange, metadata and units),
tests/stl_export_tests.rs, tests/threemf_import_tests.rs, tests/export_3dm_tests.rs,
docs/BRIDGE_INTEROPERABILITY.md. No confirmed route means not established by
these audited sources, not proof that no other prototype exists.

## Concurrent PRs

- #917 open: 3DM omissions reporting. No overlap with this change.
- #928 open: native planar trim roundtrip tests. Not duplicated.
- #958 open: accumulated spline retracing on top of #929. Not duplicated.
- #929 merged at baseline: planar spline certification.
- #848 open: multiple planar B-rep export. Not duplicated.
- #857 open: source identity and scalar modifier hardening. Only the independent
  module declaration shares src/ghx.rs; no parser/converter algorithm edits.
- #1042: native ordered fan-in dependency; #1043-#1046 native evaluation,
  UI, persistence and standard multi-output node work remain separate.

## Fixtures and acceptance

- Existing external openNURBS example:
  tests/fixtures/opennurbs/v7_my_mesh.3dm. Provenance and distribution terms in
  docs/development/3DM_MESH_IMPORT.md. No third-party file copied or modified.
- New original synthetic GHX: tests/fixtures/ghx/reviewed-endpoints.ghx.
  Not a Rhino/Grasshopper capture; no real Deconstruct Point or Dispatch type
  GUID is asserted. Existing ordered/reversed fixtures test source order.
- New independent analytic OBJ tetrahedron with 2 x 3 x 4 legs, expected
  signed volume 4 mm^3, 4 vertices, 4 faces and six edges used twice.
  Test STL (ASCII/binary), OBJ, 3MF, 3DM import-export-import.
- Existing STEP/IGES tests remain the source evidence for exact CAD exchange.
  GH binary, external Rhino/GH execution, application-level verification,
  materials and unsupported formats require additional independently licensed fixtures.
- Run cargo fmt --all -- --check; cargo check --locked --all-targets;
  cargo clippy --locked --all-targets -- -D warnings;
  cargo test --locked --all-targets. Focused tests:
  cargo test --locked --test ghx_reviewed_endpoints --test interop_mesh_precision.
  Local Rust toolchain and git DNS access unavailable; no Rust tests or CI pass
  are claimed until the exact candidate SHA is checked.
- Public format reference: https://www.rhino3d.com/kb/labs-grasshopper-fileformat/
  (GH binary / GHX XML). No proprietary runtime introduced.

Neither issue is closed by this partial integration.
