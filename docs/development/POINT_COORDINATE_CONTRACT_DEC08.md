# Point coordinate contract audit

Date: 2026-12-08

## Scope and ownership

Base: `29305e2b9b9015ac1143966cab004438eed03623`.

This change is limited to the existing point construction, extraction, and coordinate-conversion nodes:
- `Point` (Cartesian construction from X/Y/Z).
- `PointComponent` and the existing experimental X/Y/Z endpoint projection for Point outputs.
- `PointPolar`, `PointCylindrical`, and `PointToPolar`.
- `NumbersToPoints` and `PointsToNumbers`.

It does not change the Plane value/type, unit system, ordinary CAD drawing tools, Data Tree representation/evaluator, graph persistence, or the multi-output implementation.

## Existing behavior and compatibility boundaries

- `Point` constructs a world-coordinate point from X, Y, and Z. Its current UI description specifies millimetres.
- `PointComponent` is the single-axis extraction adapter (0 = X, 1 = Y, 2 = Z). The tagged experimental port graph exposes X/Y/Z numeric projections from point-producing nodes. This remains distinct from native multi-output routing in the ordinary canvas.
- `NumbersToPoints` and `PointsToNumbers` are batch/list converters. Their mask encodes an ordered, duplicate-free subset/permutation of axes (for example, 123 = XYZ and 31 = ZX); omitted axes in constructed points are zero.
- `PointPolar` and `PointCylindrical` currently use the world origin and world XY plane, with angle inputs in degrees on main. `PointToPolar` returns azimuth, elevation, and radius, with angular outputs in radians. The inverse constructor and decomposition therefore require an explicit radians-to-degrees conversion on current main.
- The current polar/cylindrical nodes do not accept an arbitrary base Plane. The public Grasshopper signatures include a base Plane and use radians; that gap is deliberately not addressed here because the Plane type is outside this task and PR #871 already owns the degree/radian input change. The cylindrical decomposition node is not currently registered.
- GH1 `Construct Point` has X/Y/Z numeric inputs and one Point output; `Deconstruct` has X/Y/Z numeric outputs. GH1 `Point Polar`, `Point Cylindrical`, and `To Polar` expose a base Plane and radian angles. GH2 has a separate `Point XYZ` constructor and separate spherical/cylindrical point components. GH1 and GH2 signatures are not conflated.

## Changes

- `PointComponent` now rejects fractional, non-finite, negative, or out-of-range axis selectors instead of truncating/clamping them to a different axis.
- `PointComponent` validates the complete input point before returning one coordinate, so an invalid unselected coordinate is not hidden.
- `PointsToNumbers` rejects a point containing NaN or infinity even if the selected mask omits that coordinate.
- Coordinate masks must be finite exact integers in the supported range before conversion to an integer. Fractional masks such as 123.5 no longer truncate to a valid mask.
- `PointToPolar` rejects a finite input point whose computed Euclidean radius overflows to infinity.
- `PointToPolar` canonicalizes signed-zero azimuth/elevation to positive zero and documents its world-XY convention. The origin and Z-axis poles use azimuth zero.

## Analytic regression coverage

`tests/point_coordinate_contract_dec08.rs` covers:
- Cartesian Point construction and the experimental X/Y/Z output IDs/order.
- Positive and negative world axes, origin, north/south poles, and zero radius for polar construction.
- Positive/negative axes and negative elevation for cylindrical construction.
- Spherical decomposition with known exact axis values and canonical pole/origin behavior.
- A non-axis-aligned spherical round trip using the existing degree-input constructor and radian-output decomposition.
- Radius overflow, signed zero, exact mask parsing, coordinate permutation, and non-finite point rejection.
- PointComponent valid axes, fractional/out-of-range selectors, and invalid unselected coordinates.

These are independent mathematical expectations. They are not captures from a running Grasshopper installation, and they do not certify full GH1/GH2 parity.

## Related work deliberately not duplicated

- PR #871: Point Polar / Point Cylindrical optional radian input and unrelated Maths/Vector work. It is open and based on an older main; this PR does not edit `src/gh_gaps.rs`.
- PR #1119 and stacked PR #1227: experimental grouped outputs and Deconstruct Point XYZ contract work. This PR does not edit `src/multi_port.rs`, `src/gh_vector.rs`, `src/standard_outputs.rs`, or the shared evaluator.
- PR #301: closed, unmerged quaternion / inverse coordinate work; no dependency is introduced.

## Validation

Required exact-head checks:
- `cargo fmt --all -- --check`
- `cargo clippy --all-targets --locked -- -D warnings`
- `cargo test --all-targets --locked`

The current execution environment has no Rust toolchain (`rustc` is unavailable), so no local Rust formatting, compilation, Clippy, or test result is claimed. Keep this PR Draft until GitHub Actions runs on the exact head SHA and all required checks pass. No main merge is requested or permitted by this task.
