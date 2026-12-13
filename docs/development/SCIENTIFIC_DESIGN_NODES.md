# Scientific design nodes — first bounded, offline slice

Base inspected: db4e2d07ffa13e790e50d19e52a29ba082d2fdcd.
Refs #268, #273, #274, #275, #663, #664, #665, #666 (do not close until all
acceptance criteria and final-SHA CI are satisfied).

## Audit and reuse

- Existing `scientific.rs` has QR least squares, polynomial fit, sparse matrix
  multiplication, bounded fitting, Pareto and sampled integration. Existing
  `math_nodes` supplies matrix multiplication/inverse and linear solve.
- `time_view_nodes` already supplies solar direction/altitude/azimuth, daily
  paths, daylight and point shadows; no duplicate solar nodes.
- `mechanism_nodes` already supplies 2R FK/IK and Jacobian, reused directly for
  yaw/pitch/pitch 3D and circle-obstacle sweep checks.
- `gh_curve_surface` supplies polygon containment and self-intersection;
  `nodes_shape` supplies Pipe and GridArray3d ordering. Mesh topology audits,
  manifold Boolean, vector helpers and STL numbered paths are reused.
- PR #219 (reconstructed small-angle bending) documented local soft move as
  unfinished; open PR #1071 addresses local-frame bend/twist/taper/stretch/cage
  maps, not radial mesh falloff. Avoid modifying its implementation files.
- Existing SubD sculpt, NoiseDeform, FieldCurlDeform and MeshThicken have different
  semantics. No new dependency, global evaluator, codec, GPU, physics or
  optimization changes. Existing NodeKind identities and schema version remain.

## New registered nodes (23)

| Issue | Node identifiers and scope |
|---|---|
| #268 | scientific_tape_gradient, scientific_tape_hessian, scientific_tape_jacobian, scientific_tensor_axis_sum, scientific_ode_linear, scientific_heat1d |
| #273 | scientific_cantilever, scientific_truss2d, scientific_truss2d_forces, scientific_thermal_resistance |
| #274 | scientific_robot_yaw_fk, scientific_robot_yaw_ik, scientific_robot_trajectory, scientific_robot2r_clearance |
| #275 | scientific_image_luminance, scientific_image_contours, scientific_image_height_mesh, scientific_image_resample |
| #663 | scientific_assembly_connections, scientific_assembly_blocks |
| #664 | scientific_circle_packing |
| #665 | scientific_mesh_frame_rods |
| #666 | scientific_local_deform |

All nodes reuse the existing scientific branch-list dispatch. Numeric lists
are row-major; scalar and individual geometry inputs use the matched branch's
first item. Output records remain flattened within that branch. No hidden
unit conversion: length geometry inputs use model units; structural/thermal
calculations explicitly require SI, joint angles degrees (tape trig radians).
Units on tape variables and coefficients must be consistent; the numeric
protocol cannot enforce dimensional algebra. Long loops check cancellation;
native Boolean/QR calls are bounded and checked before/after, not interrupted
inside the backend. No timing guarantee.

## Numerical protocol and limitations

### Mathematics
Tape initial list: first n variables, remaining values constants (max 128).
Each triple [opcode,a,b] appends one slot, both operand indices must precede
the result. Unary instructions ignore b. 0 add, 1 subtract, 2 multiply,
3 divide, 4 sin, 5 cos, 6 exp, 7 ln, 8 negate. 512 instructions, 16 variables.
Gradient returns [f,df/dx...]; Hessian returns [f,gradient...,row-major H].
The tape does not differentiate arbitrary graph geometry or existing script
nodes. The vector Jacobian node takes a list of 1–16 zero-based output slot
indices (including initial slots; duplicates preserve their order) and reuses
one built tape for reverse differentiation. Output is all selected values,
then the m×n row-major Jacobian. General matrix factorization nodes are pending. Tensor axis sum supports rank 1–4,
4096 values, 0-based axes. Existing analytic mathematical surface examples
(e.g. examples/mathematical/catenoid.morph) remain unchanged.
ODE y'=Ay, n<=16, adaptive RK4 step doubling with absolute local error
estimate and maximum 4096 trials; not a global error guarantee or stiff solver.
Heat: 1D uniform grid, fixed ends, explicit CFL alpha*dt/dx²<=0.5,
at most 1 million point-steps. General ODE/PDE, adaptive quadrature and
additional decompositions/fractals remain pending.

### Architecture
Cantilever: Euler–Bernoulli, end point load, output displacement m, slope rad,
moment N m; constant E,I; small-deflection, static elastic model.
Truss: [x,y] m, each member [i,j,E Pa,A m²], loads [Fx,Fy] N,
fixed DOF indices [2*i,2*i+1]; up to 32 nodes and 256 members. Uses normalized
rank-aware QR and a locally scaled free-DOF equilibrium residual check.
The reaction/axial-force node shares this stiffness assembly and solve:
[Rx,Ry for each node, then axial force for each member in input order] in N,
with tension positive, compression negative, zero reactions on free DOFs.
No buckling, yielding, frame
bending, seismic, dynamic or code-compliance verification; no structural
certification. Thermal resistance is steady 1D conduction without convection,
radiation, weather data or wind flow. Solar reference tests already exist in
time_view_nodes; no new solar validation was executed. Wind/environment IO
and broader structural result visualization remain pending.

### Robotics
Yaw/pitch/pitch (positive radial plane; yaw ambiguous on the vertical axis).
Reuses existing planar two-link solver (links 0.01–100000 model units).
Inverse additionally rejects elbow singularities where |sin(q2)| <= 1e-8
and verifies the 3D tip residual <= 1e-9 times the total link length.
Trajectory cubic smoothstep preserves
joint limits between endpoints, but does not check speed/acceleration limits.
Sweep checks *linear* interpolation of planar 2R against one circular obstacle;
positive conservative clearance lower bound => clear, sampled contact => -1,
otherwise 0/inconclusive. The bound subtracts maximum link travel over half
a sample interval plus a rounding margin. This is not a formal interval
certificate, not general 3D collision or hardware control. General joint-chain
IK, arbitrary obstacles and motion planning remain pending.

### Image
sRGB normalized channels -> linear Rec.709 luminance. Row-major input starts
at bottom row (flip top-down image sources first). At most 4096 pixels.
Mask contours use exposed cell edges with outer CCW / hole CW orientation;
diagonal touching is rejected rather than guessed. Height field is a
closed piecewise-linear mesh above a planar base with positive thickness.
The numeric bilinear resampler maps pixel centers with clamped edges,
bounded input/output to 4096 samples each (dimensions 1–128); singleton
output samples the source center. Use linear-light samples when needed.
Downsampling does not perform anti-alias filtering. No PNG file-picker/decode,
calibrated camera reconstruction or arbitrary 3D recovery. Use numeric
sample lists; example image-heightfield.morph demonstrates sample-to-mesh.
The unchanged STL writer/reader are exercised by an integration test with
the example's independent 450 model-unit³ volume and closed topology.

### Discrete design and geometry
Connections: 1-based ID = 1+(z*ny+y)*nx+x, triples [A,B,axis],
positive-direction neighbors only; <=1024 IDs. Tenon blocks use native
box meshes and Boolean; <=64 blocks. Width+2*clearance < size/2 and
depth+clearance < size/4 avoids perpendicular socket interference.
Ordered output matches 1-based STL numbered_path when exported in this
order with separate files; actual UI split/export may reorder bodies.
Only square tenons on cubic blocks, not arbitrary connection rules or
physical assembly order. Sample assembly-tenons.morph and volume/adjacency
tests included. Added real binary STL separate-file export/reimport tests
that assert the returned filenames and post-quantization closed topology
and volumes. No automatic export or real printer fit verification.

Packing: closed sampled XY polygon with <=256 distinct points, no curved
boundaries/holes. Deterministic hex grid, max 8192 candidates/512 circles,
verify point containment, edge distance and all pairwise distances. Does not
claim global optimum; radius remains the input, output centers are points.
A fixed two-second cooperative wall-clock deadline is composed with
the existing cancellation callback (checked in curve validation and candidate
iteration). A timeout returns an error, not a clock-dependent partial layout.
This is not a hard preemptive guarantee for a backend call.

Frame: unique mesh edges or boundary edges, <=256 capped Pipe rods
(3–32 sides; 4 is a square section with circumradius r). Optional exact-mesh
Boolean fusion <=64 rods, existing 8192-triangle operand limit. Validate
closed/oriented topology, not an arbitrary polygon inset; a triangulated
square uses boundary mode to omit diagonal. Disconnected components may
remain; no guarantee all arbitrary configurations fuse or print. Tests now
exercise separate rods and the optional fused square via the actual STL writer
and parser, checking topology, positive bounded volume and an open center.
Non-manifold input edges and degenerate triangles are rejected.

Local deformation: constant/linear/smoothstep weight within radius; outside
unchanged. Radial or directional, explicit direction at center. Reject
radial crossing through center and degenerate mesh; no global
self-intersection guarantee, no precise NURBS/B-rep deformation. Even
zero-strength identity requires a valid nondegenerate input mesh. Tests
cover constant/linear/smoothstep displacement, the exact radius boundary,
radial crossing, cancellation and identity.

## Independent expectations and validation

Tests in each domain use explicit analytic values, not the implementation
as oracle: x²y at (2,3) -> [12,12,4,6,4,4,0]; 2×2×2 axis reduction
[4,6,12,14]; y'=y at 1 s -> e; 3-cell heat fixture -> 50 K center;
cantilever 0.001333333333 m / 0.001 rad; axial displacement 1e-6 m;
wall 10 W/m²; 3R reference tip (0,2,1); sRGB(0.5)=0.21404114048223255;
3×3 ring signed areas [-1,9]; height solid 10 model-unit³; four grid
connections; tenon 1004 and socket 994.676 model-unit³. Circle packing
checks distances and deterministic result, frame checks rod count and
closed topology, local deformation checks center and unchanged outside.
Graph tests cover registry, serialization, branch paths and example loading.

Independent authoring-time Python/SymPy/NumPy calculations confirmed the
listed AD, tensor, ODE analytic value, heat, beam/truss/wall, sRGB and volume
expectations; the 2×2 height fixture also had opposite directed edge uses
and signed volume 10 within rounding. These are **not execution of Rust**.

Follow-up independent SymPy/NumPy calculations confirmed the 3-output
Jacobian [3,2,1,1,1,0], 2×2-to-3×3 bilinear sample values, axial force/reaction
equilibrium for both tension and compression, planar 2R singular determinant,
smoothstep displacement 1.296, heightfield example volume 450, and socket
volume 994.676. These seven reference checks are not execution of Rust.

No Rust toolchain or direct repository network was available in the authoring
container. Rustfmt, compilation, strict clippy, actual unit/integration
tests and Windows/Linux CI are unverified; formatting has not been run
and may fail the required fmt gate. No performance or Rhino parity claims.
Before merge: run cargo fmt --all, cargo check --all-targets --locked,
cargo clippy --all-targets --locked -- -D warnings, cargo test --all-targets
--locked on Linux/Windows, verify the final head SHA and resolve failures.
Keep all eight issues open until their remaining acceptance criteria pass.
