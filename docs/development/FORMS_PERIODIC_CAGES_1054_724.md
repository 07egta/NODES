# Forms periodic cages / hybrid geometry audit (#1054, #724)

Base: 29305e2b9b9015ac1143966cab004438eed03623 (main at audit).
This is a partial, independent library implementation; it does not close either issue.

## Coordination and source

- #1144 owns the hybrid shape reference, exact/approximate classification, metadata and gates.
- #1309 owns the QuadRemesh quality oracle; #1078 owns native quad retopology.
- #1313 owns mixed crease lineage; #1314 owns SDF meshing analytics; #1315 owns voxel morphology.
- #725 owns plane/quadball nodes, #1079 direct cage editing, #868 limit vertices, #806 attributed sparse voxel storage.
- No changes to those implementations, existing node discriminants, graph persistence, the native CAD kernel, GPU or dependencies.
- Source concept only: [SolidCraft Forms documentation](https://github.com/tangency-labs/solidcraft/blob/feb7a6ceaafe7c436fd439ac3932cfeb60b3b636/docs/forms.md), MIT OR Apache-2.0. Reviewed public behavior, not upstream implementation. No upstream code, text, icons or UI imported.
- Existing exact CAD ring torus (kernel_bridge::torus and tests/omega46_solidcraft_torus.rs) is distinct from a Forms control cage.

At audit, exact-head Check runs for #1144 (47844051928), #1313 (47944705335), #1314 (47944701726) and #1315 (47944738656) failed Linux formatting and skipped downstream native gates and Windows. #1309 (47944561934) passed Linux and Windows, but its manual JS oracle is not automatically invoked by the standard Check. These are old PR heads, not evidence for this branch.

## Added

Independent public functions forms_primitives::torus_cage and tube_cage use Cage::from_stored. Torus radii refer to the control vertices, not the limit or fitted CAD surface. Tube means a straight hollow material boundary, annular caps, with optional permanent rim creases. Both periodic seams reuse vertex IDs, winding is outward, control faces are quads, and topology is genus one. Input dimensions are positive millimetres; horn/spindle tori, zero wall thickness, non-finite values, invalid segment counts and cancellation fail. Both directions are bounded to 4..=64; 4096 control points maximum. No implicit fallback to an exact cylinder, nor an assumption that the analytic torus survives subdivision.

Pipe along an arbitrary path, junctions, self-intersection certification, GUI/node registration (coordinate NodeKind append with #725), CAD fit certification, and user-defined face/point attributes remain open. Tube is a NODES-defined straight profile, not a verified reproduction of every SolidCraft Tube option.

## Independent numerical reference (not native execution)

The closed regular torus control grid is sampled from (R+r cos v)(cos u,sin u), r sin v with R=30 mm and r=8 mm. Regular periodic Catmull-Clark refinement is independently obtained by the tensor product of one-dimensional cubic B-spline dyadic rules: even points (prev + 6*current + next)/8, odd points (current + next)/2. Apply three levels, triangulate the periodic grid, and compute residual to the analytic torus using abs(hypot(hypot(x,y)-R,z)-r). Signed volume is the sum of oriented tetrahedron determinants / 6. Reference analytic volume is 2*pi^2*R*r^2. JavaScript arithmetic executed independently of the Rust source.

| Control segments (both directions) | Preview vertices / triangles | Sampled max residual mm | RMS mm | Volume error | Raw preview payload bytes |
|---|---:|---:|---:|---:|---:|
| 8 | 4096 / 8192 | 4.389981867 | 2.155085056 | 33.6455% | 196608 |
| 16 | 16384 / 32768 | 1.146611147 | 0.601548277 | 9.7095% | 786432 |
| 32 | 65536 / 131072 | 0.289869816 | 0.154003857 | 2.5187% | 3145728 |

Payload = 24 bytes per XYZ and 12 per triangle, not RSS/allocator peak. 8 and 16 segment reference maxima are asserted in native tests; 32 is reference-only. Sampled residual is not a symmetric Hausdorff or certified distance bound. The large coarse-resolution error is why an exact CAD torus must never be replaced by the Forms cage silently. For a general smooth regular cage, ACC patch midpoints are independently checked against periodic uniform cubic weights [1,23,23,1]/48 in each direction; exactness relative to that spline is not exactness relative to analytic radii. ACC refuses creased cages instead of silently dropping sharpness.

## Conversion boundaries / acceptance

| Route | Contract / remaining issue |
|---|---|
| NURBS / B-rep -> preview Mesh | Approximate; #1144 owns metadata and measured error gates; no inverse guarantee |
| Mesh -> SubD | Control mesh is not the limit surface; #1078 owns quad construction; triangulation alone cannot recover original quad topology |
| Smooth regular SubD -> ACC NURBS | Mathematical spline locus on regular patches; extraordinary vertices approximate; CAD sewing independently unverified |
| Creased SubD -> ACC / B-rep | Existing API rejects; rim/sharp tags are not silently dropped |
| SDF -> Mesh | Sampled extraction with resolution and clipping limits; #1314 owns topology oracle |
| Voxel -> Mesh | Occupancy boundary, not original analytic surface; #806/#1144 binding not landed |
| Mesh/SubD -> original NURBS/B-rep/SDF/Voxel | No general lossless inverse; explicit fitting/voxelization, tolerances and attribute correspondence required |

## Native reproduction and remaining gates

Run cargo fmt --all -- --check; cargo check --all-targets --locked; cargo clippy --all-targets --locked -- -D warnings; cargo test --locked --test forms_periodic_cages -- --nocapture --test-threads=1.
The tests include closed consistently oriented genus-one topology and one connected component, analytic residual, volume orientation, regular ACC midpoint oracle, exact rim tag set, one-step finite-sharpness decay, baked project serialization and evaluation, validation and cancellation. The baked fixture deliberately uses an existing Cage-producing node as a storage carrier, not a newly registered Forms node. Native tests print actual elapsed time and raw payload separately from reference data.
Opt-in CAD sewing diagnostic: cargo test --locked --test forms_periodic_cages smooth_torus_brep_sewing_diagnostic -- --ignored --nocapture. It is not part of default CI and must pass before claiming B-rep sewing support.
Local git clone failed DNS and Rust/Cargo/rustfmt are unavailable. Native measurements, real CAD conversion/round trips, certified distance, wall thickness after smoothing, all attributes and Windows GUI are unverified until executed. Default Check runs the new non-ignored integration tests; no change to CI configuration. No merge or issue closure.
