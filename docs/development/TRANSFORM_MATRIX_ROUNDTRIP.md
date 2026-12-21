# Three-point orientation and affine matrix application

Scope: independent follow-up to merged #300. #405 concerns curve/surface
nodes, not this work. Open #896 covers seven local-frame nodes and legacy
negative scales; #979 covers affine performance. Neither is required here.

## Contracts

- OrientThreePoints: six point inputs define two ordered, right-handed
  frames. Default fit=0 is rigid; fit=1 maps all three reference points
  exactly and preserves signed distance along the plane normal. Reversing
  the source and target gives the inverse. Coincident or nearly collinear
  frames are rejected.
- ApplyAffineMatrix: three XYZ rows, translation XYZ, inverse flag. The
  homogeneous bottom row is fixed to (0,0,0,1), column-vector convention:
  q=A*p+t, inverse p=A^-1*(q-t). Sequential nodes apply in graph order.
  Singular and nearly singular row-normalized matrices are rejected.
  Negative determinant reverses triangle winding to preserve outward face
  orientation, including inverse operations.
- OrientFrames and direction alignment normalize magnitude independently
  of model units; normalized near-collinear frame directions still fail.
- Point, mesh, polyline and exact NURBS curve are supported by the existing
  affine dispatcher. No new Value or DataType variant, no stored normal
  channel, no native Transform wire, perspective, Surface/B-rep/Cage
  support, or Rhino-runtime compatibility claim. Existing coordinate and
  mesh-degeneracy bounds apply.

Public comparison: https://grasshopperdocs.com/components/grasshoppertransform/orient.html ,
https://grasshopperdocs.com/components/grasshoppertransform/transformMatrix.html ,
https://www.rhino3d.com/docs/grasshopper2/specs/ (Triangle Mapping,
Invert Transformation, Transform Shape). NODES's four Point inputs are
an explicit local adapter, not the GH Transform value type.

## Verification

`cargo test --locked --test transform_matrix_roundtrip` and
`cargo test --locked gh_gaps::tests`. Test analytic point coordinates,
non-uniform scale, shear, reflection, winding, inverse, exact rational
curve evaluation, triangle mapping, near-zero directions, singular and
invalid inputs, cancellation and stable serialized kind names.
Rust/Cargo is unavailable in the authoring sandbox, so tests and rustfmt
are pending CI. Do not interpret the added tests as passed.
