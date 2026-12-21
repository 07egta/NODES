# Area / Volume output contract (#1046)

Public Grasshopper component signatures:
- [Area](https://grasshopperdocs.com/components/grasshoppersurface/area.html): Area (A, Number), Centroid (C, Point); breps, meshes, planar closed curves.
- [Volume](https://grasshopperdocs.com/components/grasshoppersurface/volume.html): Volume (V, Number), Centroid (C, Point); closed breps and meshes.
- [RhinoCommon AreaMassProperties](https://developer.rhino3d.com/api/rhinocommon/type/rhino.geometry.areamassproperties/) and [VolumeMassProperties](https://developer.rhino3d.com/api/rhinocommon/type/rhino.geometry.volumemassproperties/) distinguish world-coordinate area and volume centroids.
- [GH reversal discussion](https://www.grasshopper3d.com/forum/topics/negative-volume?overrideMobileRedirect=1): negative volume for reversed solids is observed in GH1. No current GH runtime oracle is available.

## Node-local scope

`mass_outputs::ports` and `solve` publish Number and Point trees with stable IDs 4 and 5 in component order. Port zero and legacy XYZ IDs 1–3 remain reserved. The input is one transformed geometry tree; sparse paths, empty branches and item order are preserved. The old single-output nodes are unmodified; the legacy mixed-mode ExactCentroid is not used as the Area output of a closed solid.

| Node variants | Existing API | Boundary |
| --- | --- | --- |
| MeshArea, MeshCenter | mesh_fabrication::area_center | Open meshes allowed; zero or nonfinite measure refused. |
| MeshVolume, MeshVolumeCentroid | signed_volume + solidcraft_geom::Mesh::mass_properties | Indexed closure and consistent winding required; sign preserved. Existing kernels must agree on magnitude. |
| ExactArea | Body::certified_planar_area / certified_planar_area_centroid | Certified planar line/arc faces including holes; open or closed. |
| ExactVolume | guarded solidcraft_kernel::measure_mass | Closed native B-rep only, signed volume, no preview fallback. |
| CurveArea, CurveAreaCentroid | kernel_ops::planar_patch + certified native area | Closed planar certified line/arc boundaries. |
| SurfaceArea | existing Surface::area and affine plane midpoint | Affine planes only; legacy integration-step control is not needed for affine planes. |
| BrepArea, BrepVolume | ClosedSolid::area / volume and existing area_center | Legacy axis-aligned boxes; surface and volume center coincide. |

A noncertified curved/trimmed B-rep, curved surface or freeform curve has no certified area centroid in the current exposed API. This grouped contract rejects it rather than pairing scalar area with an unrelated centroid or silently measuring a display mesh. Scalar legacy behavior remains available. Mesh self-intersections and incorrectly nested shells are not certified by the existing indexed audit; extreme numerical scale, kernel tessellation precision and native orientation remain kernel limitations. The mesh mass API checks cancellation before/after its bounded but noninterruptible call. Errors are atomic (no per-item null representation). No claims of all-GH matching or production graph routing.

## Coordination

Main already has experimental PortProject routing for XYZ/Dispatch, not arbitrary output trees. #1117/#1130 own graph/evaluator migration; #1119 owns the existing node-local standard-output table (including its own MeshArea/MeshCenter pair). This isolated module avoids editing that concurrently changing file. At integration, delegate its overlapping MeshArea/MeshCenter entries to this module instead of maintaining two implementations; the port identifiers and order match. Register/routable graph ports only through the production contracts. No kernel, legacy scalar, editor, codec, catalog or evaluator changes.

Independent expected-value tests: `cargo test --locked --test mass_outputs_1046` (full Check workflow also includes fmt/check/strict Clippy/all-target tests). Local Rust tooling and direct Git network were unavailable in the authoring environment, so no local compile/test success is asserted. Exact commit and CI results must be checked before merge.
