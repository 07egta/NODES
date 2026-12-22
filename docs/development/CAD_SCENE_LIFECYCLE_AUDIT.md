# Independent CAD lifecycle acceptance audit (#1062 / #403)

## Pinned upstream evidence (2026-12-08)

- [#1134](https://github.com/07egta/NODES/pull/1134) at `99aa98472eab0354d94b3a14da100149f8d5b67a`: independent scene, exact Bake/codec reuse, explicit references, object revision, History integration, diagnostics. The [Check](https://github.com/07egta/NODES/actions/runs/47842729121) failed formatting; compilation/tests skipped.
- [#1319](https://github.com/07egta/NODES/pull/1319) at `1ecad8d78fba8bc88c2c533145da6ccf6842ed56`: separate six-kind metadata/slot fixtures. [Check](https://github.com/07egta/NODES/actions/runs/47945660393) failed inherited formatting; no test pass established. Remains a sibling stack and is not copied here.
- [#1222](https://github.com/07egta/NODES/pull/1222) at `98a684a8be438ce9e5f8871564aedf6338bb83ae`: exact duplicate, verified-reference cycle fixes, two inherited fmt fixes. [Check](https://github.com/07egta/NODES/actions/runs/47938171922) failed at tests/cad_scene.rs:484; this stack makes precisely that test-only fmt correction.
- Main observed at `29305e2b9b9015ac1143966cab004438eed03623`: compare reported the chosen parent 49 commits behind and five ahead. No attempt to rebase or change other branches.

## Added fixture

`cargo test --locked --test cad_scene_disk_lifecycle` runs five independent cases (exact circle, rational NURBS surface, native box B-rep, mesh, SubD with hard and semi-sharp edges). Each uses a separate real temporary directory and Japanese .morph filename, public save/load and save_with_backup (including byte-for-byte backup check), original graph preservation, independent geometry and metadata edits, undo/redo before save, two independently stale references across reload, cancel/delete rejection, selective reference refresh preserving a downstream connection, explicit source refresh, source detach, reference detach and final deletion without destroying snapshots. Geometry checks compare circle representation, exact surface parameters, B-rep native closure/face/edge counts/volume and preview bounds (1e-6; not proof of complete face identity), mesh vertices/triangles and SubD cage/crease data. Box volume also has an analytic dimension-based expectation.

## Remaining acceptance gaps

- Local Rust/Cargo/rustfmt unavailable; direct GitHub clone DNS failed. Fixture authored against pinned public APIs, not executed locally. Record exact head Check before claiming success. Windows interactive UI remains untested.
- #1134 uses primary-output slots (not stable PortRef), manually refreshed graph snapshots (not live references), named layers (not integrated layer IDs), and opaque string metadata. Typed materials/groups, cross-document links, subshape persistent IDs, GUI viewport/selection/direct-edit integration, and integration with current main and the sibling #1319 remain open. Do not treat the fixture as proof of these contracts.
- Old pristine v1 files remain the existing #1134 coverage; older readers reject scene-bearing files, not silently discard them. Unsupported periodic forms and analytic-surface placements, mirror/singular transforms, STEP B-rep limits, and storage limits remain inherited.
- No production code, codec, schema, geometry kernel, app or workflow modifications. Keep draft; do not close #1062/#403.
