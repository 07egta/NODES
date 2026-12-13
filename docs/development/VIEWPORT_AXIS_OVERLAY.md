# Viewport axis overlay

Base: `54b8034b38e25038460ccc14e0ae30952ddf6565`. Scope: existing `Viewport::paint_axes` and its display-only fixture, no navigation, view cube, named views, raster or projection-cache changes. Keep the current minimum viewport size and lower-right placement. The overlay should consume the already computed Camera right/up basis and eye direction, never mutate it.

Initial audit: fixed-length projected rays currently use the same right/up sign as Camera::project; their text anchors can coincide when the view is along an axis or when projections are collinear. Translucent backing and identical colors on both themes make contrast dependent on scene content. Plan: opaque themed backing, contrast-safe XYZ ink, separate labels with bounded non-overlapping positions, and a distinct end-on marker with annotation. No new dependencies.

Fixtures: canonical and orbit camera orientations, aligned/overlapping projections, deterministic placement and bounds, dark/light contrast, and small viewport suppression. Check existing Check workflow on the resulting commit. Actual Windows screenshots and native testing are not yet available in this environment.

Related open PRs inspected: #1170 (display/section), #1419 (camera preset), #924 (dimensions), #975 (picking). These touch viewport.rs; their inspected patches do not replace paint_axes. Recheck before review; no automatic merge.
