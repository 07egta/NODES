# Numeric input boundary audit (2026-12-08)

Base: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`. Scope: allocation boundaries and invalid input propagation; no geometry kernel or scalar math changes.

| Boundary | Base behavior / audit |
| --- | --- |
| `parameters::parse_numeric_input` | Rejects non-finite literals and expression results. Regression fixture covers signed zero, divide-by-zero, overflow. |
| `Graph::validate`, `graph_api::validate_numeric`, `engine::node_inputs`, `checked_tree` | Existing finite, type/range and result-size checks. No changes to graph/evaluator contracts. |
| `gcode::resample_ring` | Rounded perimeter/spacing was converted to usize and passed to Vec::with_capacity before any point limit; a huge finite ratio or infinity can saturate the cast. Reject bad spacing/coordinates, non-finite area/perimeter, and > MAX_POINTS before allocation; propagate explicit errors through direct export, contour and spiral. Use existing 800,000-point G-code job budget; direct export now also rejects an individual ring beyond that bound. Degenerate rings retain their Option behavior. |
| `gcode::bounds` / `planned_layers` | Min/max could ignore a NaN mixed with finite coordinates. Invalid layer sizes entered the layer loop or were misclassified; explicit finite/positive layer validation added. |
| `gcode_nodes::contour_paths` / `spiral_paths` | Guard accumulated wall and spiral point limits before retaining/growing outputs; existing downstream validation still applies. This is not a complete G-code memory-budget audit. |
| `viewport::raster_dimensions` / `raster::triangle_inverse` | Production viewport already caps raster pixels to 1,500,000 and filters invalid geometry. Standalone Frame constructors use saturating multiplication followed by infallible allocation: unchecked dimensions could still panic; no proven user-input path bypassing viewport cap was found. #842/#866 change raster internals; coordinate fallible dimension allocation with them. Added public raster regression fixture, no changes to raster or viewport production code. |
| `compute` / `import` / `ghx` / `persistence` | Existing finite checks or resource limits were inspected. Not exhaustive; no changes. |

Open overlap: #709 changes infill in gcode/gcode_nodes, #708 changes color planning; separate hunks, do not replace those functions. #805 print dimensions and #949 output verification are separate. Infill row progress and cumulative infill allocation, arbitrary public raster dimensions, and broader geometry/GPU adversarial paths remain follow-ups. Do not claim a reproduced GUI crash or complete coverage.

Verification required on exact head: `cargo fmt --all -- --check`, `cargo check --all-targets --locked`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --all-targets --locked`. No local Cargo/Rust compiler; native results must come from CI.
