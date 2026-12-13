# Curve generation parity increment (2026-12-07)

Base: `f19b5ba7308be052fc06a8657c065667c6e0b027`. Refs #405 (related; do not close). Existing #886 covers curve/surface analysis and editing, #841 intersection, #608 extension, #612 tween, #560 division and #825 spline kernel work. This increment adds only primitive generation adapters and empty point-branch handling.

| GH1 component | Existing NODES | New result / remaining limitation |
|---|---|---|
| Line / Line SDL | curve_line, curve_line_sdl | Already exact degree-one; unchanged |
| Polyline | curve_polyline | Already exact degree-one; empty branch preserved |
| Circle / CNR / 3Pt | circle, curve_circle_cnr, curve_circle_three | curve_circle_in_frame supplies arbitrary plane and seam |
| Arc / 3Pt / SED | curve_arc, curve_arc_three, arc_start_end_tangent | curve_arc_in_frame adds radian start/end and signed traversal |
| Ellipse | curve_ellipse | curve_ellipse_in_frame adds arbitrary plane; focal outputs not implemented |
| Rectangle | rectangle, rectangle_two_point, curve_rectangle_three | curve_rectangle_in_frame adds two intervals and exact circular corners |
| Polygon | polygon, polygon_by_edge | curve_polygon_in_frame adds plane and exact circular corners |
| Bezier / NURBS / Interpolate | curve_bezier, curve_nurbs, curve_weighted_nurbs, curve_interpolate | Existing mathematical constructors; empty branches preserved; interpolation remains chord-length, up to 128 points, no periodic or tangent constraints |

The new frame uses three existing Point ports (origin, X direction, Y direction hint), not a new Plane type. X is normalized; Y is orthogonalized into a right-handed frame; zero/parallel directions rejected. Rounding requires strictly positive remaining straight spans; touching or overlapping corner arcs are rejected, not silently clamped. Profiles use exact degree-one or piecewise rational degree-two NURBS with tangent spans. Preview resolution is not the curve representation. Existing node IDs and ports remain unchanged. Numeric/point branches use ordinary item matching; spline list settings retain existing FirstItem semantics. No kernel or analysis/editing changes, no new dependency. No GH executable comparison: public contracts are design references, not a full parity claim. Not all GH1 multi-output ports or GH2 conic variants are covered.

Public references: https://grasshopperdocs.com/addons/grasshopper-curve.html ; https://grasshopperdocs.com/components/grasshoppercurve/arc.html ; https://grasshopperdocs.com/components/grasshoppercurve/ellipse.html ; https://grasshopperdocs.com/components/grasshoppercurve/rectangle.html ; https://grasshopperdocs.com/components/grasshoppercurve/polygon.html ; https://www.rhino3d.com/docs/grasshopper2/specs/ .

Verification: `cargo test --locked --test curve_generation_frames`; `cargo fmt --all -- --check`; `cargo clippy --all-targets --locked -- -D warnings`. These commands require the repository toolchain; not run locally in this connector-only environment. The tests cover analytical conics, degree/length of rounded profiles, invalid inputs, empty spline branches, and saved/reloaded graph matching.
