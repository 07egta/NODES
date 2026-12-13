# 2D exchange readiness: paper writer-input fixture

Baseline: [dac48aa80d8bcca6874aae5bbde51c106a82bd45](https://github.com/07egta/NODES/commit/dac48aa80d8bcca6874aae5bbde51c106a82bd45). This is **not** an SVG/DXF file-output qualification. Main contains paper geometry, not a connected SVG or DXF writer. The fixture is a partial, main-only handoff; no codec, projection math, Hatch, nesting, UI, dependencies, or CI workflow are changed.

## Support / verification matrix

| Feature | Main writer-input boundary | SVG file output | DXF file output |
| --- | --- | --- | --- |
| Point | ViewFrame::to_paper; no standalone paper Item | Not available | Not available |
| Line | Seg2::Line stroke | Not available | Not available |
| Open polyline | Ordered line strokes | Not available | Not available |
| Closed polyline | Explicit closed flag; same endpoints alone do not imply closure | Not available | Not available |
| Circle and clockwise arc | Seg2::Arc, exact radius and signed sweep | Not available | Not available |
| Cubic, rational conic, degree-4 Bézier | Exact Seg2 control data, weight/degree | Not available | Not available |
| Coordinates / scale | Lower-left, y-up, mm, 1:2 / 1:1 / 2:1 | Not available | Not available |
| Supported attributes | Group ID, kind/layer name, item order, paper stroke width and closure | Not available | Not available |
| Color / arbitrary user layer / line pattern | Not represented by this paper stroke API | Not tested | Not tested |

Evidence at baseline: `src/lib.rs`, `src/file_picker.rs`, `crates/sc-geom/src/paper.rs` and `crates/sc-geom/src/drawing_view.rs`. The paper module explicitly describes future writers; the picker has no SVG/DXF task. A point is only a coordinate test, not a claimed export.

## Independent expectations

`tests/fixtures/paper_output_contract/planar.json` stores input and literal expected paper scenes. For the top view with centre (4,-2) and paper position (100,80), hand-derived paper coordinates are (100 + s(x-4), 80 + s(y+2)), with s = 1/2, 1, 2. E.g. the line from (-4,-6) to (8,0) becomes (96,78) to (102,81) at 1:2 and (84,72) to (108,84) at 2:1. Arc radii scale, sweep/weights/degrees do not; widths are already paper millimetres. The two identical triangular paths have distinct explicit closure flags. Midpoints are independent closed-form values (cubic Bernstein, rational quadratic, degree-four Bernstein, circle/arc trigonometry). The fixture includes a depth-offset point to check XY projection only. The integration test checks exact stored data and JSON round trip, then reads the validated Prepared boundary and checks interior samples to 1e-9 mm.

Run: `cargo test --locked --test paper_output_contract`. Root tests are included in the existing Check workflow. This is not a claim of execution or external application compatibility; see the PR for exact-head CI status. Inkscape, LibreCAD and other viewers are deferred until a native writer exists.

## Coordination

#936 and #1109 own SVG/DXF codecs. #1430, #1723, #1727 already cover SVG geometry/units; #1428, #1433, #1724, #1725 cover DXF OCS/entity/layer/units. #1076 owns paper-space layout, #1488 owns papercraft writers, #1888/#1892/#1896 own export chooser work. This fixture exercises the existing shared paper data boundary only and adds separate root test/fixture/document paths. Do not close #261 or merge this Draft on the strength of input-only coverage.
