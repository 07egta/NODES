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

## Implemented scope

A validated, renderer-independent PBR descriptor, bounded texture references,
shared material IDs and graph-node assignments, seven presets and feature-support
reporting are implemented in `src/material.rs`, exported as `nodes::material`. Only the new module, its one library export, and this note are
owned here. No changes to GPU, raster, illumination, UVs, layers, geometry,
file parsers or .morph persistence. The runtime library is not yet wired to
the application. Material-defined appearance is NOT supported by the
current viewport; fixed preview colors do not constitute material support.

## Data contract

| Field | Data validation | Current viewport |
| --- | --- | --- |
| Base color | encoded sRGB, each channel 0..1; linear conversion available | data only |
| Roughness, metallic | finite 0..1 | data only |
| Opacity / transmission | independent finite 0..1 factors; glass uses full coverage | data only |
| IOR | finite 1..4 (chosen model bound) | data only |
| Normal map | linear RGB, explicit positive/negative Y convention, scale 0..8 | data only |
| Emission | sRGB color, relative linear strength 0..1e6 | data only |
| Texture references | seven typed slots, scalar channels or RGB, UV set 0..7 | data only |

The preview already uses fixed selection/theme colors and software shading.
None of the material-driven fields reaches that rendering path. No texture
images are decoded or sampled, no refraction or transparency sorting is
performed. Asset names are project-relative forward-slash references, not
URLs; a future loader must check symlink containment, missing assets,
decoding budgets and actual UV availability. These strings are not file
access permissions.

The library stores at most 4096 definitions, with monotonically allocated
IDs scoped to one library instance, and at most MAX_NODES node assignments.
Definitions are validated before insertion or replacement; no mutable
reference to a stored definition is exposed. Duplicate labels are allowed,
IDs are not reused, deletion of a used definition is refused, and bulk
assignment checks every target against the graph before mutation. Duplicate
creates an independent definition without assignments. Callers must keep
the library with its owning graph, prune deleted nodes and discard it when
replacing a document. There is no automatic node lifecycle hook, per-face
assignment, stable direct-object ID, UI or persistent material table yet.
Standalone descriptor serde round-trip is distinct from .morph persistence.

Preset values are starting points rather than measured optical constants:
matte/glossy plastic, aluminium, polished steel, glass, ceramic, emissive.
The aluminium roughness is isotropic, not a brushed anisotropy simulation.

## Validation and coordination

Eleven unit tests are authored: preset validity, invalid numeric data,
linear light conversion, typed texture slots, invalid paths/UV sets,
descriptor JSON round-trip, shared edits and duplicates, atomic invalid
changes, deletion and non-reused IDs, size/ID limits, and truthful viewport
support. Local source review only: the local container cannot resolve
github.com and has no rustc, cargo or rustfmt on PATH. Compilation, format,
Clippy, test execution and Windows GUI verification are not confirmed.
Run cargo fmt --all -- --check, cargo test --lib material::tests,
cargo clippy --all-targets -- -D warnings and required CI before merge.

Related open work #1016 (session layers), #1021 (inspector), #1017
(camera), #952 (glTF interchange), and #1005 (mesh attributes) remains
independent. Their functionality is not modified here. Reconcile only the
additive module export in src/lib.rs if another PR touches that shared file.
No dependencies added. Refs #1067/#1050, not a completion of either.
