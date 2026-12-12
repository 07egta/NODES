# Offline CAD acceptance scope (2026-12-08)

Base main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.

## Inspected paths
- GUI startup: `src/main.rs`, `src/startup.rs`, `src/app.rs`; launches locally through eframe/Glow, with optional local startup diagnostics. No internet check was found in these paths.
- Native graph editing and evaluator: `src/model.rs`, `src/engine.rs`, `src/remote_nodes.rs`. The Japanese "wireless"/remote nodes are graph-internal named connections, not network sockets.
- Save and load: `src/persistence.rs`; bounded, local filesystem operations with atomic staging.
- Export: `src/stl_export.rs`, `src/persistence.rs`, and `src/bin/nodes-cli.rs`; exports operate on local evaluated meshes.
- Templates: `src/templates.rs` contains in-process editable graphs.
- `Cargo.toml` lists local geometry vendor paths; dependency acquisition is a **build-time** concern, not a runtime CAD operation.

## Fixture
`tests/offline_core_cad_lifecycle.rs` exercises native graph create/edit, independent original preservation, UTF-8 project save/reload, actual evaluator output, and binary STL export. The other case verifies that an unavailable endpoint is not needed by the local point-graph lifecycle. No external AI transport or network-enabled feature is invoked.

Run on the pinned head:

```sh
cargo test --locked --test offline_core_cad_lifecycle
```

## Limits / follow-up
These tests **do not physically disable networking**. A fake/unreachable endpoint is not proof that the application cannot emit traffic. A clean disconnected Windows GUI session, launch with a missing DNS/default route, actual network telemetry, format-by-format and normal CAD interaction still require an isolated VM/operator run. #1588 has a separate Windows blocked-outbound packaged startup/save smoke; do not duplicate its workflow or treat its firewall test as complete VM isolation.

No external AI protocol, auto-connect policy, update/download path, renderer, project schema, geometry algorithms, or packaging has been changed. No production network dependency requiring a safe local fix was demonstrated by the inspected core paths; this PR is explicitly a **partial acceptance fixture**, not a claim that all GUI interactions are already verified offline.
