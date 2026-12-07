# Paper-space layout

Refs #1067, #1050 (partial). Base `b6adb9e7688104acc1971ac87c617ca8b9fc0699`.

Reuse `solidcraft_geom::drawing_sheet`, `drawing_view`, `title_block` and `paper::Scene::prepare`. Add an in-memory multi-sheet layout and fixed-scale detail contract with physical page size and print window. No project serialization, Make2D, annotation generation, hatch, camera or writer engine changes. `paper.rs` currently provides validated strokes/fills but explicitly lacks text, clipping and writers in this checkout. #936 is an open SVG curve-exchange PR, not an integrated sheet exporter; do not depend on it. Local Rust and git network are unavailable; CI is required. No existing PDF/SVG sheet writer or physical print claimed.
