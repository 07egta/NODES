# File interoperability audit — #1048 / #261

Initial baseline: `b6adb9e7688104acc1971ac87c617ca8b9fc0699`.
Updated main: `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd` (2026-12-07).
This is a source audit,
not a compatibility certification. No geometry kernel or dependency changes.

## Native endpoint bridge

`ghx::endpoint_migration::inspect_endpoints` retains the original bounded
inspection and exact source XML, plus source/target instance GUIDs, indexed
ports, ordered source slots and evidence distinguishing archived outputs from
unverified implicit outputs. Standalone slider evidence requires an archived
finite slider value. Direct sources mixed into an indexed component are kept
in the archive but refused as ambiguous targets. `bind_reviewed_wires` wires an explicitly prepared
native PortProject using caller-reviewed GUID-to-PortRef/input-key bindings.
It never resolves by display name or falls back to primary. A missing binding,
missing/implicit unverified output, aliased output, occupied input, incompatible
type or native cycle fails without changing the supplied project. The archive
is returned alongside the candidate; it is not embedded in the native format.
It is a wire-only adapter, not a general converter or a new graph model.

Current PortProject enforces one wire per input. The old binding API refuses
ordered fan-in. New `plan_reviewed_wires` produces ordered native `Vec<Wire>`
using the existing Wire/PortRef types and canonical input keys without lowering
to a merge node. It rejects ambiguous identities, duplicate routes, missing
bindings and baked or unknown input targets. This is not an executable graph:
the consumer of #1117 must combine it with existing routes and atomically call
`PortGraph::from_parts` or `replace_inputs_batch` to validate types, declarations,
limits and cycles. Tests use both ordered/reversed fixtures and compare the
exact authored sequence. No compile-time dependency on the unmerged PR is added.
Existing two-slider Addition scalar conversion remains unchanged. Automatic XYZ and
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
| PLY | no route in main mesh import dispatcher; #1166 pending | binary mesh, optional body colour | f64 writer; no native roundtrip claim |
| glTF | no confirmed route | no confirmed route | not in audited general mesh dispatcher/export enum; scene/material support unverified |
| GLB | no confirmed route | no confirmed route | same as glTF |
| DXF | no confirmed route | no confirmed route | no verified 2D CAD codec in audited entrypoints |
| SVG | no confirmed main route; #936 pending | same | standalone static SVG path exchange proposed; application integration unverified |
| FBX | no confirmed route | no confirmed route | no confirmed native codec; mesh, hierarchy and units require separately licensed fixtures |
| USD | no confirmed route | no confirmed route | no confirmed native codec; layer/scene composition and units unverified |
| E57 | no confirmed route | no confirmed route | point-cloud processing #947 is not an E57 file codec; scan poses, units and attributes unverified |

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
- #1166: indexed PLY reader and independently generated trimesh fixture; no duplicate codec here.
- #952: glTF/GLB static scene codec; #1109: text DXF; #936: SVG; #946: 3MF Core components. All open at this audit.
- #1108: STEP metadata; #840/#1097: IGES exact spline/record validation; #940: STL/OBJ streaming; #1101/#918: 3DM mesh and curved B-rep work.
- #1117 (#1042): native ordered fan-in dependency; #1043-#1046 native evaluation,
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
  Previous head baaf6d97472e0deecb4833f46fd21a3364e9ebd4 failed the Check
  formatting step (run 47823940492); check, Clippy and tests were skipped.
  Applied the logged rustfmt changes, plus regression coverage for an occupied
  input, an invalid output ID and an ambiguous mixed-layout target. Added
  the ordered wire handoff test and absent slider-value refusal.
  Local Rust toolchain and git DNS access unavailable; the updated exact SHA
  requires fresh CI. No passing result is claimed.
- Public format reference: https://www.rhino3d.com/kb/labs-grasshopper-fileformat/
  (GH binary / GHX XML). No proprietary runtime introduced.

Neither issue is closed by this partial integration.

## Dec 8 follow-up: actual archives and parameter class IDs

Refs #1048, #261. Main audited: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`. The prior head
`7612a5c1b667613cfa274be9ff30272c2f748235` failed only the observed formatting step
([Check 47842449300](https://github.com/07egta/NODES/actions/runs/47842449300));
check/Clippy/tests were skipped. Applied both reported formatting diffs.

- [McNeel file format](https://www.rhino3d.com/kb/labs-grasshopper-fileformat/)
  documents GHX as a nested dictionary archive, not a complete component schema.
  [Component parameter server](https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.gh-componentparamserver/)
  exposes ordered parameter lists and lookup by InstanceGuid; [IGH_Param](https://developer.rhino3d.com/api/grasshopper/html/T_Grasshopper_Kernel_IGH_Param.htm)
  exposes source parameters. Modern archived InputId/OutputId identify parameter
  classes, not individual wire endpoints. Preserve their explicit slot associations
  separately, including unconnected ports; reject duplicate/invalid class slots.
  Missing type metadata is not guessed, and a type GUID is not a source fallback.
- External fixture included unchanged from
  [Speckle GrasshopperAsyncComponent](https://github.com/specklesystems/GrasshopperAsyncComponent/blob/867e6d724f0ad519d3190f04e7a08206dcc92e45/SampleGhFile.ghx),
  Apache-2.0, Git blob `1f66ade8c8bfdb258006eaf0abb4b012509ce46e`.
  Upstream license copied alongside the fixture. Actual archived slider value 769,
  target input index 0, third-party component and its output instance GUID are
  independently asserted; this is **not** a real multi-output evaluation fixture.
- McNeel's public [test_param_outparam_index.ghx](https://github.com/mcneel/rhinocodetests/blob/e86738465bf376b8230729d14448ab09f5aebecb/_temp/tests_rhinogh/test_param_outparam_index.ghx)
  (blob `c345ce6e61b6525ce9541d26b15c75dc5fce8ab7`) contains a modern script output
  at index 1 and a two-source Match Text input. The GUIDs, class ID and source
  order were inspected from the original XML. No redistribution license was found;
  the original is not copied. With an authorized local original, run:
  `NODES_GHX_REAL_FIXTURE=/path/to/test_param_outparam_index.ghx cargo test --test ghx_reviewed_endpoints external_mcneel_nonprimary_and_fan_in -- --ignored --exact`.
  This opt-in regression is not run in the ordinary CI. Scripts/plugins are never executed.
- #857 retains ownership of general parser changes; #1117 owns native ordered
  fan-in; #1119 owns native standard output mapping. Reviewed bindings remain
  explicit and strict conversion remains conservative; full automatic GHX
  conversion/evaluation is not claimed. GHX export, native save, and evaluator untouched.
- No local Rust binaries or direct Git DNS. The new head requires CI;
  tests and external fixture execution are not yet claimed successful.
