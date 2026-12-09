# 3D viewport frame scaling benchmark (Draft)

Pinned main: `ce63f51c848f4d91eea199396165a292f2e11f2d` (2026-12-09 JST).

Scope: existing software-depth viewport, independent triangle-count and preview-item-count sweeps; cold scene, warm idle and deterministic camera-motion CPU frame measurements. Windows/Intel Arc physical presentation is a separate capture, not inferred from headless CPU timings. No changes to product renderer, LOD, instancing, graph evaluation, dependencies or shared CI.

Initial overlap review: #1192 (LOD), #1198 (culling), #1196 (scene adoption), #866 (raster allocation), #1517 (shading budget), #1796/#1807 (LOD correctness), #1531 (native GL prototype), #801 (stock edit latency), #1839 (GL pipeline/present audit). Keep independent; no dependency on unmerged implementations. Recheck before publication.

Local environment is Linux x86_64, with no Cargo/Rust on PATH, no /dev/dri and failed direct GitHub DNS. Physical Windows/Intel Arc and full viewport timings are not measured here. Keep Draft and do not merge.
