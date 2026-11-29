# Ω063 — 大規模グラフ可視化・自動配置

Base inspected: e0ba6a0db6947954963824bd88fcb2312ec690fe (main), 2026-11-29 JST.
Prior #187 (OMEGA 107 ORDER) closed without merge: documentation only, no layout implementation. Reuse its design reasoning rather than cherry-picking an obsolete base.
#211 edits app/canvas/theme; #202 coordinates multi-output migration. Keep this change limited to auto-arrange and its tests; no schema/registry changes. No main push or merge.
Existing canvas already has cached minimap, wire bounds clipping, visible node culling, curve wires, zoom-dependent detail, and manual alignment. See src/canvas.rs and src/canvas_perf.rs. Do not replace those or claim newly implemented.
Current auto_arrange uses longest-path depth and two linear node lookups per node; it ignores crossing quality and can exceed the serialized position limit (+/- 1,000,000).

## References and approach
- Sugiyama, Tagawa, Toda (1981), hierarchical drawing: https://doi.org/10.1109/TSMC.1981.4308636 — rank assignment and bounded barycenter-style crossing heuristic (independent implementation, not optimal crossing solver).
- SideFX Houdini public layout behavior: https://www.sidefx.com/docs/houdini/network/layout.html — separate explicit whole/selected layout from manual positioning.
- https://www.sidefx.com/docs/houdini/network/organize.html — network box folding as a future distinct visual-only task.
- GH1 developer guide: https://developer.rhino3d.com/guides/grasshopper/ ; GH2 introduction: https://www.rhino3d.com/stories/grasshopper-2/ ; GH2 specs: https://www.rhino3d.com/docs/grasshopper2/specs/ . These are research starting points, not verified layout equivalence.
- Existing project architectural limits: docs/ARCHITECTURE.md, CONTRIBUTING.md, docs/development/STATUS.md, NODE_COVERAGE.md.
No third-party implementation/graphics or new dependencies.

## Planned first unit
Deterministic longest-path ranks and bounded neighbor-order sweeps using indexed adjacency; choose an arrangement only if its adjacent-layer crossing proxy does not regress. Validate coordinate extent before editing; preserve nodes, edges, groups, notes, parameters, IDs, selection, and existing manual layout unless the explicit command is invoked. Stable tie-breaks use IDs, not storage order. Large chain that cannot fit within the coordinate limits must not corrupt the project. Distinguish crossing proxy (adjacent-rank edges) from rendered curve intersections; do not claim exact crossing counts or global optimality.
Tests: crossing fixture, storage order/idempotence, 1k/10k synthetic graph, oversize rollback, unchanged topology. Existing history/Undo path must be checked. Keep folding groups, routing modes, selected-only scope and native drag latency as follow-up rather than changing shared contracts.

## Validation state
This chat has GitHub connector write access but no local Rust compiler or GitHub DNS in the container. CI is the build gate; do not mark ready or merge without passing fmt/check/clippy/test/build on Linux/Windows and native GUI checks. Main Check run 46223150981 was in progress at audit.
