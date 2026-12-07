# Lighting environment (work record)

Base main: `b6adb9e7688104acc1971ac87c617ca8b9fc0699`. Refs #1067, #273 (do not close). Current `src/viewport.rs` is CPU per-vertex preview shading, not a physical renderer. Implement validated settings and a minimal adapter to existing surface coloring; retain default behavior, avoid camera/navigation, raster, material, shaders, ray tracing, physics and project codecs. Point/spot preview will be explicitly approximate; area and HDRI will be explicitly settings-only. No new dependencies. Exact build and Windows verification pending.
