# Native heal: refuse sample-only planar promotion (#259, #407)

Baseline: `29305e2b9b9015ac1143966cab004438eed03623`. This is a narrow kernel repair, not a claim to complete either umbrella issue.

## Defect and contract

`heal::planar_surfaces` used only edge samples and a 5×5 surface grid with the body-scale modelling tolerance. A shallow but nonzero taper or NURBS bulge could be replaced by a Plane, then participate in coplanar merging or certified planar mass queries. A sampled residual below modelling tolerance is not a proof of equal geometry.

The new guard checks every control point of polynomial and positive-weight rational spline surfaces in a local plane chart, with a 128-epsilon relative roundoff allowance and a 65,536-point work cap. Revolutions require the entire native profile to have constant axial height, plus finite affine placement. Unknown intersection-curve profiles, unsupported weights, nonfinite positions and uncertified supports keep their original surface. The existing boundary check and orientation logic are retained. This is a sufficient, conservative floating-point structural test, not an exact-arithmetic certificate; legitimate planar trimmed subsets or ill-conditioned placements can be declined.

## Scope and remaining work

- #825 handles NURBS basis/derivatives; #828 intersection; #827 trim/untrim; #826 shared trim boundaries; #837/#869 Boolean candidate/seam; #810 checked Boolean approximation status; #523 sewing identity; #833/#856/#1022 fillet; #1028 chamfer; #1024 shell; #893 offset; #860/#1027/#980 trimmed mass quadrature; #897 cylindrical area; #890/#1023/#1084 repair/validation; #750/#752/#764 certified volume. These have their own diffs; this change does not modify their files inspected for this audit.
- Still open: general trimmed-surface quadrature wiring and error bounds, signed mass moments, freeform rolling-ball fillets and variable-radius extremes, general trim/Boolean certification, STEP round-trip of curved trims, and repair report/provenance. The legacy sampled intersection-edge fitting and near-coplanar merge tolerances are unchanged. Display meshes are not treated as certificates.
- The private unit tests include polynomial/rational analytic midpoint values, a deliberately shallow bump at scales 1e-6, 1 and 1e6, nonfinite/unsupported weights, shallow revolved line profiles, local translated coordinates, and the work bound. The independent root integration test exercises full native revolutions and a closed-form volume reference at two scales; its volume tolerance is numerical, not a certification. The kernel unit tests require the explicit package invocation below.

## Reproduce

```sh
cargo fmt --all -- --check
cargo test --locked -p solidcraft-kernel --lib planar_support
cargo test --locked --test kernel_heal_planarity_259_407
cargo clippy --all-targets --locked -- -D warnings
```

No local Rust toolchain or clone access was available during authoring. Do not count these commands as executed until CI/job logs confirm them on the submitted SHA. The existing Check workflow exercises the root integration test on Linux/Windows if it reaches the test stage; the explicit kernel unit command is separate from the root default-member test. A dedicated path-filtered workflow runs the package tests against the actual PR head SHA; neither workflow should be counted as passing until its run completes.
