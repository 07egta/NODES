# 3DM free geometry and mixed-file audit

Baseline: `29305e2b9b9015ac1143966cab004438eed03623`. Refs #261 (partial, do not close).

## Source audit, not runtime results

| Input / field | NODES public import at baseline | NODES public export at baseline |
|---|---|---|
| Standalone point | No point output | SceneSelection counts unsupported |
| Standalone curve (including rational NURBS) | No curve output | SceneSelection counts unsupported |
| Standalone surface (including rational NURBS) | No surface output | SceneSelection counts unsupported |
| Planar B-rep | Single-shell planar faces / straight edges, no placement; may reject unsupported bodies | At most one planar B-rep, no mesh fallback |
| Curved B-rep | Rejected / skipped, not tessellated | Rejected / skipped, not tessellated |
| Standalone mesh | Standalone tessellations merged; quads triangulated | Mesh vertices and triangles; native archive 70 |
| Units | Codec supplies millimetres | Millimetres; original unit metadata not represented |
| Layers, names, colors, materials | Geometry-only return types | No corresponding writer arguments |
| Mixed files | Each API projects onto its geometry subset, no free-object count in mesh result; B-rep warnings are body-level | Selection reports omitted unsupported values |

Sources: [mesh reader](../../src/import/rhino.rs), [B-rep reader](../../src/import/rhino_brep.rs), [writer](../../src/export_3dm.rs), [selection](../../src/export_3dm/selection.rs). The underlying vendored codec has free geometry tests, but codec coverage is not NODES product coverage. No changes to shared CAD codec, NURBS kernel, selection or import behavior.

## Coordination

#1427 independently covers mesh/planar B-rep × mm/cm/m/inch × color source, layer/name/material; #1101 mesh admission/loss reporting; #918 curved B-rep; #848 multiple bodies; #957 face planarity; #928 trim. This change adds only standalone free-object/mixed-file coverage, a mesh positive control and separate CI; no dependence on unmerged PRs. See #1427 for the dedicated unit and attribute matrix. No full-fidelity claim.

## Reproduction

The original synthetic point, rational quarter-circle, ruled rational surface, triangle and box are defined in `scripts/audit_3dm_free_geometry.py` and licensed MIT OR Apache-2.0. No third-party geometry is copied. The independent [rhino3dm 8.17.0 API](https://mcneel.github.io/rhino3dm/python/api/NurbsCurve.html), based on [openNURBS](https://github.com/mcneel/opennurbs), creates archive 70/80 files, then rereads them and checks analytic locations, radius, midpoint, rationality, degree/order and topology before comparing any NODES output. Source generation is distinct from NODES. Raw codec inventory is diagnostic only (includes support geometry, not object counts).

```sh
python3 -m venv .venv-rhino
.venv-rhino/bin/pip install --only-binary=:all: rhino3dm==8.17.0
cargo build --locked --example rhino_free_geometry_audit
.venv-rhino/bin/python scripts/audit_3dm_free_geometry.py --self-test
.venv-rhino/bin/python scripts/audit_3dm_free_geometry.py --sha "$(git rev-parse HEAD)" --probe target/debug/examples/rhino_free_geometry_audit --output /tmp/nodes-3dm-free-audit
```

Use a new output directory. 12 planned cases: six object combinations × two archive versions. Report contains per-route rejected/accepted/errors, object types, sample coordinates, topology, source/output SHA-256 and actual checkout SHA. The mesh and B-rep outputs are evaluated separately, never concatenated to imply full fidelity. A missing/changed object is not preserved. `--strict` returns nonzero on any fidelity loss; CI without strict mode only checks harness, expected baseline omissions, positive controls and independent source validity. B-rep subset is reported without assuming success. Sampled fidelity is not full knot/control-point or trim certification; no exact free-form round trip is currently exposed by NODES.

Local environment lacks Rust, rhino3dm and GitHub DNS. Binary fixture generation, execution and numerical results are unverified until candidate CI runs. No Rhino desktop application was used; archive 80 is not proof of Rhino 8/9 GUI interoperability. Original unit metadata and full attributes remain separate work. Do not merge this Draft.
