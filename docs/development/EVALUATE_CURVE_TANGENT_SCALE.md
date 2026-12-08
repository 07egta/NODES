# Evaluate Curve tangent scale and non-NURBS fixtures

This is a narrow follow-up to #1238, based on its head `150b687a9c326e8adc998c578fa6c32f92a64057`.
#1119 head `c85cf7bafb20256b160f033b166224b285407097` is incorporated as a second parent
to inherit its already-authored formatting fixes (no changes to its branch).
The two parent-only paths may appear in the PR diff until #1238 incorporates #1119.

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
- Reversed trimmed helix H(u)=(2cos(2pi*u),2sin(2pi*u),3u), u in [1/4,3/4].
  Independent endpoint/interior positions, reversed unit derivative directions,
  and zero angles; verify native and normalized inputs.

The parent has seven native Evaluate Curve fixtures including constant and
stationary curves, nonuniform domain, exact corners, reversed trims, and
rational lines. These two tests do not replace those cases.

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
