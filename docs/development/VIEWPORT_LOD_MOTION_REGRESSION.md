# Continuous viewport LOD regression handoff

This is a stacked, test-focused follow-up to Draft #1192, pinned at `eded8f60e06e82da96bc6a546ea86652171f9d64`. Start-of-task main: `b6e148016e1a7a6c5827b76f21647addb8bc2685` (parent two commits ahead / six behind). Parent #1192 owns the production sample-exact LOD; do not merge an alternative hysteresis implementation on top of it. #1519 owns native-preview detail, #1175 retained mesh sampling, #1198 culling, #1196 asynchronous scene adoption, #1517 adaptive shading. None are modified here. Only two exact formatting changes from parent Check run 47936603819 are included to unblock compilation and tests.

## What the tests cover

- Across repeated 1-pixel logical-extent crossings, an isolated node at an index the old every-fourth rule would omit stays visible when the full raster covers a sample. Compare every pixel and resolved pick owner to full retained-scene rendering, for both projections and 1.0/1.25 raster scales. Small pan changes exercise subpixel sample phase.
- Headless egui frames on actual shared preview inputs: dense valid offscreen grid plus a visible micro-face, repeated camera zoom, pending evaluation using the previous scene, completed replacement geometry with the same node ID, selection change, updated texture and idle cache reuse. Reference RGBA and owners are compared on each frame; the cached owner map and texture upload events are checked independently. Wireframe and painter modes retain the face.
- This is a raster-quality contract, not a promise that any subpixel triangle covers a physical sample, nor that faces omitted by the unchanged scene cap are rendered. Sample-exact LOD need not wait for an idle timeout: it is full retained-scene raster quality even while moving. No simplifier, frustum culling, source geometry, export, or scheduling changes.

## Verification

```text
cargo fmt --all -- --check
cargo test --locked --bin NODES lod_motion_tests -- --nocapture
cargo test --locked --bin NODES lod_tests
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

Local Rust/Cargo and direct git network are unavailable in the connector environment. Tests are authored, not locally executed. Parent Linux formatting failure and skipped Windows job are recorded in [run 47936603819](https://github.com/07egta/NODES/actions/runs/47936603819); child exact-head CI is separate. On Windows Intel Arc, open a dense scene, continuously zoom across the subpixel boundary, pan/orbit, edit a parameter, stop; compare the retained-scene image and pick results with a full-reference build at matched camera and DPI, including 100%/125%/150% scaling, and record frame-time percentiles and any disappearing objects. Real hardware not verified. Keep draft; do not merge parent or child automatically.
