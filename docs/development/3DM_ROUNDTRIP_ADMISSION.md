# 3DM round-trip admission and compatibility snapshot (#261)

Audited base: `b6adb9e7688104acc1971ac87c617ca8b9fc0699` (main, 2026-12-07).
This is a format-specific snapshot, not a claim of Rhino 9 feature parity or an update
to the historical Rhino 9 evidence ledger.

## Compatibility matrix

| Data | NODES import on audited main | NODES export on audited main | Fidelity / remaining work |
| --- | --- | --- | --- |
| Standalone triangle mesh | Geometry in mm; concatenates objects | Archive 70; separate meshes | Positions/triangle indices only; new admission checks in this PR. Native Rhino cross-check for new cases not run. |
| Quad/n-gon mesh | Codec triangulates faces; n-gon grouping is not carried by Mesh | Triangles only | Not topology-identical. No quad or n-gon round-trip guarantee. |
| Mesh normals, UVs, colors | Not carried by current Mesh | Not carried | No attribute round trip; not fixed here. |
| Standalone NURBS curves | No dedicated exact 3DM application path | Not collected by current exporter | Degree, knots, weights, domain, periodicity and direction still need independent read/write tests. |
| Standalone NURBS surfaces | No dedicated exact 3DM application path | Not collected | Need parameterization, rational weights and periodic seam preservation. |
| Planar B-rep | Single-shell straight-edge bodies; certified degree-1 NURBS plane carriers | One planar body, no preview mesh substitution | Rhino-originated archive 70/80 fixtures, internal box/sheet round trips exist. #853 and #854 merged. |
| Planar trims / holes | Supported subset of straight edges and loops | Explicit planar pcurves | #883 merged; prior native Rhino evidence covers a particular hole fixture, not arbitrary trims. #928 open. |
| Curved or rational B-rep | Rejected by main planar path | Rejected/skipped with diagnostic | #918 open, depends on #916. Curved B-rep export still needs separate implementation. |
| Multiple B-rep bodies | Reader attempts each body, scene API reports failed ones | One body; additional bodies warned/skipped | #848 open; vector-only import wrapper still discards scene warnings. Not addressed in this PR. |
| SubD | No dedicated application adapter from Rhino SubD to cage | Cage not collected | Control cage, creases, holes, limit-surface semantics unverified. No mesh substitution counts as SubD support. |
| Layers, names, visibility, material, object UUID, user strings | Not mapped into the application geometry result | Not reconstructed from Mesh/Brep | Metadata round trip not supported. Geometry depth decode is not a full document preservation contract. |
| Blocks / instances | Explicitly rejected by `reject_blocks` | No native block output | Definition graph, nested transforms and instancing not supported. Exploding is a lossy workaround, not a round trip. |
| Rhino 9 archive 90 | Vendored codec permits recognized V9 tables only if empty; unsupported nonempty records receive guidance | No; writer targets archive 70 | #883 merged. Synthetic empty-table fixture tests exist. No general native archive 90 certification. |

Source: `src/import/rhino.rs`, `src/import/rhino_brep.rs`,
`src/export_3dm.rs`, `src/export_3dm/brep.rs`, `src/model.rs`,
`tests/import_3dm_brep_tests.rs`, `tests/export_3dm_tests.rs`,
`docs/development/RHINO9_COMPATIBILITY.md`, [issue #261](https://github.com/07egta/NODES/issues/261).
The historical ledger predates the merge of #853/#854/#883; its original experimental
observations are preserved, but its open/merged status must not be treated as current.

## Change in this PR

The native codec accepts a larger geometry range than NODES' standalone mesh reader.
Previously, an export could succeed even though the resulting mesh exceeded the reader's
aggregate vertex/triangle budget, coordinate range or minimum twice-area threshold.
The new checks run before writing the archive and use the reader's current limits:

- 250,000 vertices and 500,000 triangles combined across nonempty standalone meshes;
- finite coordinates with absolute value at most 1e9 mm;
- all triangle indices valid and cross-product magnitude at least 1e-12 mm².

No welding, dropping individual invalid faces, coordinate clamping or triangulation is
performed during export. A rejected export leaves an existing destination untouched.
Empty meshes continue to produce warnings in the summary-returning APIs. The size-only
`write_meshes` helper now refuses warnings because its return type cannot convey them.
Codec warning-level losses now appear in `Export3dmSummary::warnings`; error-level losses
still abort. This does not implement import metadata preservation, a full-scene importer,
or explicit user acknowledgment in the desktop UI (#917/#1010).

## Test evidence and commands

New integration test `tests/rhino_mesh_admission_roundtrip.rs` contains six tests:
non-f32-representable translated coordinates, small valid triangles, rejected degenerate
faces, coordinate limits, aggregate vertex/face limits, and preservation of an existing
destination on invalid or warning-only writes. The partial-export control checks that
the summary-returning API exposes the omission and the surviving geometry is readable.

Run on the exact candidate SHA:

```sh
cargo fmt --all -- --check
cargo check --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --test rhino_mesh_admission_roundtrip
cargo test --locked --test export_3dm_tests
cargo test --locked --test import_3dm_brep_tests
cargo test --locked --test rhino9_codec_compat
```

Rust compilation and native Rhino validation are **not yet performed for this candidate**.
No performance or compatibility percentage is claimed. Existing fixtures are not altered.

## Public format and licensing references

- [openNURBS official overview](https://developer.rhino3d.com/guides/opennurbs/what-is-opennurbs/):
  C++ read/write toolkit; commercial use is encouraged.
- [openNURBS repository and license](https://github.com/mcneel/opennurbs/blob/8.x/LICENSE):
  preserve the applicable copyright, warranty and bundled third-party notices if distributing code.
- [openNURBS guides](https://developer.rhino3d.com/guides/opennurbs/):
  separate treatment of Brep loops/edge directions, periodic geometry, knots, SubD,
  object attributes and instance definitions.
- [rhino3dm](https://github.com/mcneel/rhino3dm) (MIT wrapper) can be an independent
  optional test oracle, subject to its underlying openNURBS terms. It is not added as a runtime dependency.
- Existing vendored Rust codec: cadmpeg-codec-rhino 0.6.12, Apache-2.0;
  see `licenses/crates/cadmpeg-codec-rhino-0.6.12/LICENSE` and `SOURCE.txt`.

This PR adds no dependencies, upstream source code or third-party fixtures. No proprietary
Rhino SDK or Rhino installation is required by the product.

## Coordination

Independent of #918 (curved B-rep reader), #957/#958 (planarity/edge certification),
#928/#879 (trim workflow), #917/#1010/#1011/#1012 (desktop export selection and feedback).
#848 also changes `src/export_3dm.rs` and scene budgets; this PR changes only mesh
admission, warning propagation and the size-only writer. The small shared call-site
and import-list changes must be reconciled and requalified when either lands first.
STEP, IGES, DXF, GH, persistence and geometry kernels are out of scope.
