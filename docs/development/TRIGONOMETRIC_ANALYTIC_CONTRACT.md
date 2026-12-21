# Trigonometric and hyperbolic scalar contract

Baseline: `main` commit `29305e2b9b9015ac1143966cab004438eed03623` (2026-12-08).

## Scope

This audit covers the existing `SinRadians`, `CosRadians`, `TanRadians`, `Asin`, `Acos`, `Atan`, `Atan2`, `Sinh`, `Cosh`, and `Tanh` nodes in `src/math_nodes.rs`. It does not change node identity, the shared evaluator, unit-management infrastructure, `VectorAngle`, or the separate GH Maths reciprocal nodes in `src/gh_maths.rs`.

## Grasshopper public reference

The Grasshopper Maths v1.0.0007 public index lists Sine, Cosine, Tangent, ArcSine, ArcCosine, and ArcTangent among its 102 components. The component pages describe generic input/output data and the mathematical operation, but do not publish detailed floating-point pole, error, or tolerance rules.

McNeel's official Simple Mathematics component example registers an Angle input and a Radians boolean whose default is `true`; when false it converts degrees to radians before calling `Math.Sin`, `Math.Cos`, and `Math.Tan`. This supports radians as the standard/default trigonometric convention. NODES keeps its explicit `(rad)` node names and labels. The ArcSine/ArcCosine/ArcTangent pages do not explicitly state output units; NODES returns principal angles in radians, consistent with the .NET inverse-trig convention and the Degrees/Radians conversion components. The GH1 index lists unary ArcTangent but not Atan2; NODES Atan2 is treated as an additional quadrant-aware extension, not a named-component parity claim.

The published Grasshopper Maths v1 index does not list Sinh, Cosh, or Tanh. These remain NODES mathematical extensions; this audit establishes their mathematical contracts, not one-to-one GH1 component compatibility. GH2 is a separate specification and is not used as evidence for GH1 component counts or behavior.

## Mathematical contract

| Node | Input domain | Output / range | Periodicity / extrema / singularities |
| --- | --- | --- | --- |
| SinRadians | finite real radians | [-1, 1] | Period 2π; maxima 1 at π/2 + 2kπ; minima -1 at -π/2 + 2kπ; no poles |
| CosRadians | finite real radians | [-1, 1] | Period 2π; maxima 1 at 2kπ; minima -1 at π + 2kπ; no poles |
| TanRadians | finite real radians | real-valued where defined | Period π; real poles at π/2 + kπ; no finite extrema |
| Asin | [-1, 1] | principal radians [-π/2, π/2] | Monotone increasing; endpoint values ±π/2 |
| Acos | [-1, 1] | principal radians [0, π] | Monotone decreasing; endpoint values π and 0 |
| Atan | finite real | principal radians (-π/2, π/2) | Monotone increasing; horizontal limits ±π/2; no finite singularity |
| Atan2(Y, X) | finite pair except (0, 0) | signed principal radians [-π, π] | Quadrant-aware; branch cut on negative X axis; origin rejected |
| Sinh | finite real | real-valued | Odd, strictly increasing, nonperiodic; no finite extrema or poles |
| Cosh | finite real | [1, +∞) | Even, nonperiodic; unique minimum 1 at x = 0; no poles |
| Tanh | finite real | (-1, 1) mathematically | Odd, strictly increasing, nonperiodic; horizontal limits ±1; no poles |

All graph inputs are finite numbers. The existing scalar output boundary rejects NaN and Infinity rather than returning a plausible fallback. Consequently, Sinh/Cosh inputs whose mathematical result overflows binary64 return an explicit error; Tanh remains finite and saturates to the nearest representable value at large magnitude. The mathematical Atan range is open, but a very large finite binary64 input can round its result to the representable endpoint ±π/2.

## Floating-point pole handling

The previous TanRadians implementation rejected any input for which `abs(cos(x)) <= 4 * f64::EPSILON`. This classified a neighborhood of each pole as singular and rejected distinct, finite binary64 inputs. It also differed from McNeel's public sample, which directly calls `Math.Tan` and states that the trigonometric functions do not fail.

The revised implementation delegates to `f64::tan` and retains the existing finite-output check. A binary64 approximation such as `f64::consts::FRAC_PI_2` is not the exact real number π/2 (π is irrational); its tangent is therefore a large finite value. The nearest representable values on either side are finite as well. This is not a claim that the real tangent has no poles: it avoids inventing an epsilon-wide forbidden interval around an unrepresentable real singularity. Nonfinite inputs remain rejected by the numeric input boundary.

Asin/Acos numeric-control bounds are now [-1, 1], matching their real-valued domains. Connected values outside the domain still fail through the existing finite-result check (the underlying inverse function produces NaN).

## Independent analytic fixtures

`tests/trigonometric_analytic_contract.rs` checks:
- radian extrema and 2π / π periodicity at representative values away from poles;
- the rounded π/2 and its adjacent binary64 values remain finite for TanRadians;
- inverse-trig endpoints, principal values, out-of-domain values, large finite Atan inputs, Atan2 quadrants and the undefined origin;
- hyperbolic odd/even symmetry, monotonic behavior, Cosh's minimum, Tanh's limits, and Sinh/Cosh overflow refusal.

These are analytic/API tests, not measurements against a running Rhino/Grasshopper instance. The public component pages do not specify the exact floating-point error behavior, so no bit-for-bit GH runtime equivalence is claimed.

## Reproduction

```sh
cargo test --locked --test trigonometric_analytic_contract
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

No dependency, lockfile, evaluator, Data Tree, unit system, Vector Angle, or persistence changes are included.
