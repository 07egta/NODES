# GOOD DESIGN Ω05 — 3D viewport

Base: f6852d1e98923d9549c369d75bfdf59ab95ed8cd (main, inspected 2026-11-29 JST).

Scope: improve the native Rust viewport without changing the graph, geometry kernel, project serialization or eframe backend. Existing selection/preview cache and print/cage controls must remain functional. Checked AGENTS.md, architecture, STATUS, existing viewport correctness work and open PR titles; no overlapping viewport-specific PR identified at start. Coordinate any app.rs changes separately.

Interaction references (behavior only, no code/assets copied):
- Rhino display modes: https://docs.mcneel.com/rhino/8/help/en-us/options/view_displaymode_options.htm
- Shapr3D Views and Appearance: https://support.shapr3d.com/hc/en-us/articles/7873944390812-Views-and-Appearance

Planned first slice: bounded quality modes, transparent preview with explicit approximate ordering, selection focus, perspective fit, picking/shading hot paths. Default behavior must remain depth-correct. Section clipping, multiple simultaneous views, GPU-native renderer and measured native GPU FPS are separate deliverables.

Verification status: source inspection only at start. Native Windows/Intel Arc operation, CI and measured performance must be recorded separately. Do not merge until validation is green.
