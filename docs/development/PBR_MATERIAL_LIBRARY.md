# PBR material library (Refs #1067, #1050)

Base: b6adb9e7688104acc1971ac87c617ca8b9fc0699 (main).
Owner: ChatGPT. Independent Rust library; no dependency on pending PRs.

## Source audit

- `src/model.rs`: NodeId and graph values have no appearance field.
- `src/viewport.rs`: PreviewItem contains only node_id, tree, selected; fixed theme/selection colors and software shading.
- `src/raster.rs`: interpolated RGB and depth, not a material or optical-transmission pipeline.
- `src/visual_color.rs`: existing encoded sRGB conversion utilities.
- #952 retains glTF PBR metadata in its own interchange codec; #1005 is mesh attribute storage. Neither is a dependency or modified here.
- #1067 (appearance, layers, drawing workflow) and parent #1050 remain open.

## Planned scope

A validated, renderer-independent PBR descriptor, bounded texture references,
shared material IDs and graph-node assignments, presets and feature-support
reporting. Only the new module, its one library export, and this note are
owned here. No changes to GPU, raster, illumination, UVs, layers, geometry,
file parsers or .morph persistence. The runtime library is not yet wired to
the application. Material-defined appearance is NOT supported by the
current viewport; fixed preview colors do not constitute material support.

Validation: pending. The local container cannot resolve github.com and has
no rustc, cargo or rustfmt on PATH. Do not merge without target-SHA CI.
