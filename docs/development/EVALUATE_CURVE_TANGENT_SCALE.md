# Evaluate Curve tangent scale and non-NURBS fixtures

This is a narrow follow-up to #1238, initially based on head `150b687a9c326e8adc998c578fa6c32f92a64057`.
After concurrent parent work, incorporated #1238 head `94e13affc523c49665d4af33b2634970a7e3e63c`.
The parent already incorporates #1119 formatting fixes; no parent or main branch was modified.

## Contract

[GH1 Evaluate Curve](https://grasshopperdocs.com/components/grasshoppercurve/evaluateCurve.html)
lists C/t and P/T/A, with A in radians.
[RhinoCommon Curve.TangentAt](https://developer.rhino3d.com/api/rhinocommon/type/rhino.geometry.curve/)
specifies a unit tangent. The old shared unit operation rejects finite derivatives
whose Euclidean norm exceeds binary64 range and can lose accuracy when the norm
is subnormal. The adapter now scales a derivative by its largest absolute
component before calling the existing unit operation, for both sides of the
angle. Zero or nonfinite derivative errors remain explicit. This does not change
the curve kernel, Curve Frame, native graph routing, matching, or port IDs.

## Independent regression expectations

- Line C(s) = (m*s,m*s,0), m=1.3e308 or the exact subnormal 2048*2^-1074.
  At s=1/2 the scaled point coordinates equal 1/2, T=(1/sqrt(2),1/sqrt(2),0),
  and A=0. Verify native and normalized inputs and stable P/T/A IDs.
- Reversed trimmed tapered elliptic helix
  H(u)=(2(1+u)cos(2pi*u),(1+u)sin(2pi*u),3u), u in [1/4,3/4].
  Independent endpoint/interior positions and reversed derivatives including
  radial growth, normalized to unit vectors, and zero angles. Verify both
  parameter spaces; the parent cylindrical helix fixture is not duplicated.

The parent has nine native Evaluate Curve fixtures including constant and
stationary curves, nonuniform domain, exact corners, reversed trims, rational
lines and circular arcs, and a constant-radius helix. These two tests do not replace those cases.

No Rhino or GH runtime available. No Rust toolchain or direct git network
available locally. The exact-head Check must pass before merge; do not claim
native success until it does. The existing Point tuple and atomic grouped errors
are still limitations of the staged #1046 API, not a new public Vector or graph
port contract.

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --test evaluate_curve_tangent_scale --locked
cargo test --test evaluate_curve_native_1046 --locked
```
