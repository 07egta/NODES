# Ω14 — Plane / Quaternion / Coordinate systems

## Baseline and ownership
- Base main: b7cce51949ef229eb655bd004d87ee9880d739ac.
- Reuse PlaneProject, PlaneCoordinates, PlanePoint, PointInPlane, PlaneNormal3Pt, PlaneAlignAxis, PlaneRotateAxis, WorldPlaneAxis, PointPolar, PointCylindrical and existing curve frames. PointPolar already uses azimuth/elevation/radius (spherical).
- #213 (gh/vector-point-20261129) owns plane fitting, flipping, plane decomposition, normal-based construction and triangle weighted points. Do not duplicate those nodes or change that PR.
- Reference inventory: https://grasshopperdocs.com/ ; https://www.rhino3d.com/docs/grasshopper2/specs/ . Independent algorithms, no proprietary source copied. GH2-inspired functions are not exact parity claims.

## New nodes (13)
| ID | Classification |
|---|---|
| quaternion_coefficients | GH2-inspired construction |
| quaternion_axis_angle | GH2-inspired construction |
| quaternion_yaw_pitch_roll | NODES extension |
| quaternion_unitize | GH2-inspired normalization |
| quaternion_inverse | GH2-inspired inversion |
| quaternion_multiply | GH2-inspired algebra |
| quaternion_slerp | GH2-inspired interpolation |
| quaternion_distance | NODES extension |
| quaternion_rotate_points | GH2-inspired rotation; NODES branch adapter |
| quaternion_to_yaw_pitch_roll | NODES extension |
| point_to_cylindrical | Coordinate extension; inverse of existing PointCylindrical |
| point_to_spherical | Coordinate extension; inverse of existing PointPolar |
| plane_equation_axis | Plane construction adapter; GH-style, not verified parity |

No GH1/GH2 binary import mapping or measured equivalence claimed.

## Numerical contract
Right-handed world frame, positive rotations counterclockwise looking from the positive axis toward the origin, active column-vector convention. Hamilton product A*B applies B then A to a vector. Angles use degrees at public ports; internal trig uses radians. Quaternion order is [w,x,y,z], exactly four finite Number values per matched branch, not a first-class Value variant. Coefficients and Hamilton product are algebraic (not automatically normalized); rotate, interpolate, distance and Euler extraction normalize. Inverse uses conjugate / squared norm; zero and unrepresentable finite-range results are errors. Scaled normalization avoids squaring the original magnitude. SLERP normalizes both ends, chooses the shortest arc by sign, and uses normalized lerp for nearly coincident endpoints. Exact 180-degree ties have multiple shortest paths; input sign can select the path. Interpolation is limited to [0,1]. Yaw/Pitch/Roll is Rz(yaw) Ry(pitch) Rx(roll). Extraction returns a point packing [yaw,pitch,roll]; at gimbal lock it chooses roll=0 and an equivalent yaw (not a unique orientation decomposition).

Each quaternion constructor consumes one value per input per matched branch. Operations that consume quaternions take List access; scalar settings are SingleItem. The existing ordinal branch matching is preserved. Flattening several quaternion branches into one is rejected, not silently paired as four independent streams. RotatePoints consumes a whole point list and keeps its order. No first-class Quaternion or Plane wire type is claimed.

Cylinder encoding [azimuth degrees,radius,z]; sphere encoding [azimuth degrees,elevation degrees,radius], azimuth from +X toward +Y in [-180,180]. At axis/origin where azimuth is undefined choose zero; origin elevation is zero. Results use the existing finite Point bound (1e9 per component), including packed radius. Plane equation ax+by+cz+d=0: return closest world-origin point, or X/Y/Z selected by component. Axis X is projected from the least-aligned world axis with deterministic ties, Y=Z×X. Zero normal is invalid. Existing units mm for geometric positions.

## Sample and verification
```sh
cargo run --bin NODES -- --build-graph examples/interop/quaternion-slerp.json quaternion-slerp.morph
cargo run --bin NODES -- --validate quaternion-slerp.morph
cargo test --lib gh_coordinates
cargo test --test gh_coordinate_graph
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
```

Sample interpolates identity to a +90-degree Z rotation at t=0.5 and rotates (10,0,0) into (5√2,5√2,0). The Euler output is (45,0,0). Tests cover product order, zero and huge norms, antipodal rotations, invalid t, gimbal lock, coordinate singularities, branch cardinality, cancellation, graph API and serialized ID.

This environment cannot clone GitHub (DNS) and has no Rust/Cargo toolchain. Tests and formatting are authored but not run here. CI required before merge. No dependency changes. Draft pending build, test, format, Clippy, and review.

## Remaining work
First-class typed Plane/Quaternion/Transform; general affine basis and decomposition with singular/reflection/conditioning diagnostics; barycentric coordinate extraction (distinct from weighted point construction); N-dimensional coordinate values; rotation-minimizing/parallel transport frames along exact curves, frame continuity, PCA orientation with repeated-eigenvalue diagnostics, left-handed conversion adapters and dedicated GH parity fixtures. These are not implemented by this increment.

AI-generated by ChatGPT (GPT-6.2).
