# Transform: local-coordinate affine batch

Base inspected: 19d5c4770a0856cd14ed42a056212862fec6d4c2. Issue #405 is specifically Curve/Surface, not a Transform umbrella; this independent batch does not close it. Existing merged #300 (frame orientation, arbitrary projection and axis-aligned box mapping), #372 (Flow/Pull), and #55 (shape interpolation) are not reimplemented. Searches for Transform, Mirror, Scale, Shear, Box Mapping, Orient, Morph and Twist PR titles did not identify an overlapping open node implementation. This is not a complete audit of all concurrent branches.

## Priorities and scope

| GH1 component / operation | NODES before | This batch / remaining |
| --- | --- | --- |
| Move | Move: scalar XYZ | MoveByVector accepts connected XYZ motion; geometry output only |
| Rotate | Rotate: world axis, degrees | RotateInPlane: origin/normal and radians |
| Rotate 3D | Rotate3d: center, axis components, degrees | Existing, not changed |
| Scale | Scale: origin only | ScaleAtPoint: arbitrary center; zero rejected by new node |
| Scale NU | ScaleXyz: world axes | ScaleInFrame: arbitrary local orthonormal frame; zero rejected |
| Mirror | Mirror: world coordinate plane, optional copy | MirrorInPlane: translated arbitrary plane; corrected mesh winding |
| Orient / Orient Direction | OrientFrames / OrientDirectionAtPoints | Existing, not changed |
| Shear / Shear Angle | Shear: world Z | ShearInFrame: local Z slopes, not GH angle/vector port parity |
| Project / Project Along | ProjectPlane / ProjectAlongPlane | Existing, not changed |
| Box Mapping | BoxMapAxisAligned | BoxMapOriented: two orthogonal boxes expressed by origins and edge vectors, affine extrapolation; not twisted box |
| Morph / Box Morph / Surface Morph | Shape interpolation / other specialized deformation | General nonlinear and UVW mappings remain unsupported by this batch |
| Twist / Bend | Existing world-axis and bounded implementations | Existing, no arbitrary finite-axis/curve parity claim |
| Transform / Compound / Inverse Transform | No dedicated Transform value in this adapter | Blocked on shared value/port representation; intentionally not modified |

All seven new nodes are **PARTIAL / runtime unverified**: existing Point values are used for vectors and explicit frame components; no GH Transform output or automatic GUID mapping. Existing geometry mapper supports points, exact-runtime curves where its affine API succeeds, and meshes. Surface, Solid, B-rep and Cage are intentionally refused, not silently converted. No Data Tree internals, Curve/Surface/Maths/Vector category implementations or geometry kernel changes. No new dependencies.

Legacy Scale and ScaleXyz retain the original port keys, coordinate semantics and positive 0.01–100 range, additionally accept the negative counterpart, and reject absolute factors below 0.01 (including zero). This is necessary because the original evaluator rejected connected negative factors as well as slider values. Both swap two triangle indices for orientation-reversing nonzero scales. Sign parity is independent of scale products. New ScaleAtPoint/ScaleInFrame explicitly reject zero. New reflection and reversed box frames also preserve winding. Oriented boxes reject short, skew or singular edges. Existing output bounds, mesh validation, item matching and preflight weight budgets are reused.

## Evidence and reproducibility

- `cargo test --locked --test transform_local_affine`: analytic translated frames, reflection involution, face winding, transform order, inverse box map, invalid frames, cancellation, saved graph with multiple points, exact rational curve basis, negative legacy factor evaluation and sample project evaluation.
- `cargo run --release --locked --example transform_local_affine_benchmark`: warmup and 7 samples for 1k, 10k, 100k per-item evaluations; reports median and maximum. This measures the node adapter, not renderer or GH.
- `examples/transform-local-affine.morph`: asymmetric panel scaled in a rotated frame and mirrored in an oblique plane.
- No local Cargo/rustfmt, direct git transport or Rhino runtime available in this authoring environment. Rust compilation, formatting, native tests, graph example and performance results are pending CI/manual execution. No numerical speedup is claimed. Do not merge before successful required checks and review. The compiled global inventory must be regenerated after integration, not fabricated by hand.

## Public specifications consulted

- McNeel GH2 component inventory: https://www.rhino3d.com/docs/grasshopper2/specs/
- GH1 component inventory: https://grasshopperdocs.com/addons/grasshopper-transform.html
- Move, Rotate, Scale, Scale NU, Mirror and Box Mapping input/output documentation: https://grasshopperdocs.com/components/grasshoppertransform/move.html ; https://grasshopperdocs.com/components/grasshoppertransform/rotate.html ; https://grasshopperdocs.com/components/grasshoppertransform/scale.html ; https://grasshopperdocs.com/components/grasshoppertransform/scaleNU.html ; https://grasshopperdocs.com/components/grasshoppertransform/mirror.html ; https://grasshopperdocs.com/components/grasshoppertransform/boxMapping.html

Analytic expectations are independent calculations from geometric definitions; not measured Grasshopper outputs. GH2 behavioral compatibility remains unverified.
