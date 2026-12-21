# Scalar interpolation contract

Base: `29305e2b9b9015ac1143966cab004438eed03623`.

This increment is limited to scalar interpolation in `src/math_nodes.rs`. It does not modify Graph Mapper or its UI, curve/NURBS interpolation, Domain Remap, the list interpolation node, the shared evaluator, or the exact affine accumulator in `src/number_interpolation.rs`.

## Linear interpolation (Lerp)

The existing exact finite-binary64 affine interpolation remains the implementation for the default mode. The new optional `mode` input is appended, so old three-input nodes remain linear:

- `0`: linear `a + t(b-a)`; finite `t` outside [0, 1] deliberately extrapolates.
- `1`: Ease In, `t²`.
- `2`: Ease Out, `1-(1-t)²`.
- `3`: Ease In-Out, cubic smoothstep `3t²-2t³`.

Modes 1–3 clamp `t` to [0, 1]. Non-finite inputs, invalid mode values, and non-finite final results are errors. The easing mode names align with the public Grasshopper animation interpolation categories (Ease In, Ease Out and Ease In And Out), but the exact formulas above are the NODES contract; the public enum does not prescribe those formulas.

## Smoothstep family

The existing `SmoothStep` node retains its first input key (`t`) and one-input behavior. Appended optional inputs provide a directed X interval, Y endpoints and selected polynomial degree:

`t, x0, x1, y0, y1, degree`

Defaults are [0, 1] → [0, 1], degree 3. The degree is one of:

- S3: `t²(3-2t)`.
- S5: `t³(10-15t+6t²)`.
- S7: `t⁴(35-84t+70t²-20t³)`.

The normalized parameter is clamped to [0, 1]; values outside the directed interval return the corresponding Y endpoint. Reversed X intervals and descending Y ranges are supported. Equal X endpoints and non-finite inputs are errors. Y mapping uses the exact affine interpolation helper, preserving endpoint bits and avoiding intermediate overflow for finite endpoints. The upper half of each polynomial is evaluated by symmetry to reduce cancellation near one.

Grasshopper 2's public Smoothstep Function exposes S3, S5 and S7 for X0, X1, Y0 and Y1. NODES currently has a single-output node contract, so this adapter selects one degree per node rather than exposing three simultaneous function outputs. This is a behavioral reference, not a claim of Rhino runtime parity.

## Cubic Bezier value

`BezierValue` uses de Casteljau evaluation and now clamps its parameter to [0, 1], consistent with its declared input range. It returns P0/P3 exactly at the endpoints. If the four scalar control values are ordered, the resulting scalar curve is monotone; arbitrary control values are not guaranteed to be monotone.

## Ownership boundaries and verification

- Graph Mapper and `math_mapper_ui.rs`: untouched.
- Curve interpolation and its parameterization work: untouched.
- Domain construction/remapping and `gh_maths.rs`: untouched.
- List smoothing/interpolation and stateful time smoothing: untouched.

`tests/scalar_interpolation_contracts.rs` contains analytic fixtures for endpoint bit preservation, extrapolation, monotonicity, directed domains, out-of-range clamping, continuity at interval boundaries, endpoint slopes, extreme finite endpoints, invalid modes and non-finite inputs. These are independent mathematical expectations. No Rhino/Grasshopper runtime execution is claimed.
